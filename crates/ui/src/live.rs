//! The "now" tab's calls to the daemon (ADR 0022): `SaveLast` and
//! `LiveBuffer`.

use std::collections::HashMap;
use std::time::Duration;

use zbus::proxy::{CacheProperties, MethodFlags};
use zbus::{Connection, OwnedVariant, Proxy};

use crate::dbus::{BUS_NAME, INTERFACE, OBJECT_PATH, SAVE_TIMEOUT, describe, describe_save_error};
use crate::now::Live;

/// How long the daemon may take to describe the buffer.
const LIVE_TIMEOUT: Duration = Duration::from_secs(5);

async fn proxy(conn: &Connection) -> zbus::Result<Proxy<'static>> {
    zbus::proxy::Builder::new(conn)
        .destination(BUS_NAME)
        .path(OBJECT_PATH)
        .interface(INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// A connection for [`live_buffer`].
///
/// # Errors
/// A message for the log.
pub async fn connect() -> Result<Connection, String> {
    zbus::connection::Builder::session()
        .method_timeout(LIVE_TIMEOUT)
        .build()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))
}

/// Saves the last `seconds` on the session bus and returns the clip's path;
/// fails after [`SAVE_TIMEOUT`].
///
/// # Errors
/// A message for the user.
pub async fn save_last_on_session_bus(seconds: u32) -> Result<String, String> {
    let conn = zbus::connection::Builder::session()
        .method_timeout(SAVE_TIMEOUT)
        .build()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    save_last(&conn, seconds).await
}

/// Calls `SaveLast`. It never starts the daemon: a new one has nothing to
/// save yet.
///
/// # Errors
/// A message for the user.
pub async fn save_last(conn: &Connection, seconds: u32) -> Result<String, String> {
    let call = async {
        proxy(conn)
            .await?
            .call_with_flags("SaveLast", MethodFlags::NO_AUTO_START, &(seconds,))
            .await
    };
    match call.await {
        Ok(Some(path)) => Ok(path),
        Ok(None) => Err("the daemon sent no answer".to_owned()),
        Err(e) => Err(describe_save_error(&e)),
    }
}

/// Calls `ChangeSource` on the session bus: the desktop's picker shows. It
/// never starts the daemon, which would record the stored screen first.
///
/// # Errors
/// A message for the user.
pub async fn change_source_on_session_bus() -> Result<(), String> {
    change_source(&connect().await?).await
}

async fn change_source(conn: &Connection) -> Result<(), String> {
    let call = async {
        proxy(conn)
            .await?
            .call_with_flags::<_, _, ()>("ChangeSource", MethodFlags::NO_AUTO_START, &())
            .await
    };
    call.await.map(|_| ()).map_err(|e| describe(&e))
}

/// Calls `LiveBuffer`, without starting the daemon. `None` while nothing is
/// recorded.
///
/// # Errors
/// A message for the log, also for a daemon that is too old to know the
/// method.
pub async fn live_buffer(conn: &Connection) -> Result<Option<Live>, String> {
    let call = async {
        proxy(conn)
            .await?
            .call_with_flags("LiveBuffer", MethodFlags::NO_AUTO_START, &())
            .await
    };
    let reply: Option<HashMap<String, OwnedVariant>> = call.await.map_err(|e| describe(&e))?;
    Ok(reply.and_then(live_from_dict))
}

/// The reply as a [`Live`]; `None` if it lacks the buffer's length, as the
/// empty reply of an idle daemon does. Unknown entries are skipped.
fn live_from_dict(mut dict: HashMap<String, OwnedVariant>) -> Option<Live> {
    fn take<T: TryFrom<OwnedVariant>>(
        dict: &mut HashMap<String, OwnedVariant>,
        key: &str,
    ) -> Option<T> {
        T::try_from(dict.remove(key)?).ok()
    }
    let mut levels: HashMap<String, Vec<u8>> = take(&mut dict, "levels").unwrap_or_default();
    Some(Live {
        window_seconds: take(&mut dict, "window_seconds")?,
        codec: take(&mut dict, "codec")?,
        height: take(&mut dict, "height"),
        framerate: take(&mut dict, "framerate")?,
        directory: take(&mut dict, "directory")?,
        level_start: take(&mut dict, "level_start")?,
        level_milliseconds: take(&mut dict, "level_milliseconds")?,
        system: levels.remove("system"),
        microphone: levels.remove("microphone"),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use zbus::Variant;

    use super::*;
    use crate::test_bus::PrivateBus;

    fn value<'a>(v: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(v.into()).unwrap()
    }

    fn dict() -> HashMap<String, OwnedVariant> {
        let levels = HashMap::from([("system", vec![1_u8, 2, 3])]);
        HashMap::from([
            ("window_seconds".to_owned(), value(60_u32)),
            ("codec".to_owned(), value("hevc")),
            ("width".to_owned(), value(2560_u32)),
            ("height".to_owned(), value(1440_u32)),
            ("framerate".to_owned(), value(60_u32)),
            ("directory".to_owned(), value("/clips")),
            ("level_start".to_owned(), value(7_u64)),
            ("level_milliseconds".to_owned(), value(100_u32)),
            ("levels".to_owned(), value(levels)),
            ("something_new".to_owned(), value(true)),
        ])
    }

    fn live() -> Live {
        Live {
            window_seconds: 60,
            codec: "hevc".into(),
            height: Some(1440),
            framerate: 60,
            directory: "/clips".into(),
            level_start: 7,
            level_milliseconds: 100,
            system: Some(vec![1, 2, 3]),
            microphone: None,
        }
    }

    #[test]
    fn reads_the_reply() {
        assert_eq!(live_from_dict(dict()), Some(live()));
        assert_eq!(live_from_dict(HashMap::new()), None);

        let mut early = dict();
        early.remove("height");
        assert_eq!(live_from_dict(early).unwrap().height, None);
    }

    struct FakeDaemon {
        recording: bool,
        saved: Mutex<Vec<u32>>,
        changes: AtomicUsize,
    }

    #[zbus::interface(name = "fyi.yoroi.Furikaerukoto1")]
    impl FakeDaemon {
        fn save_last(&self, seconds: u32) -> String {
            self.saved.lock().unwrap().push(seconds);
            "/clips/short.mp4".into()
        }

        fn change_source(&self) {
            self.changes.fetch_add(1, Ordering::SeqCst);
        }

        fn live_buffer(&self) -> HashMap<String, OwnedVariant> {
            if self.recording {
                dict()
            } else {
                HashMap::new()
            }
        }
    }

    fn serve(bus: &PrivateBus, recording: bool) -> Connection {
        let daemon = FakeDaemon {
            recording,
            saved: Mutex::default(),
            changes: AtomicUsize::new(0),
        };
        zbus::block_on(
            zbus::connection::Builder::address(bus.address.as_str())
                .name(BUS_NAME)
                .serve_at(OBJECT_PATH, daemon)
                .build(),
        )
        .expect("start fake daemon")
    }

    #[test]
    fn calls_the_daemon() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let server = serve(&bus, true);
        let client = bus.connect();
        zbus::block_on(async {
            assert_eq!(live_buffer(&client).await, Ok(Some(live())));
            assert_eq!(
                save_last(&client, 30).await,
                Ok("/clips/short.mp4".to_owned())
            );
            let daemon = server
                .object_server()
                .interface::<_, FakeDaemon>(OBJECT_PATH)
                .await
                .unwrap();
            assert_eq!(*daemon.get().await.saved.lock().unwrap(), [30]);
            assert_eq!(change_source(&client).await, Ok(()));
            assert_eq!(daemon.get().await.changes.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn an_idle_daemon_has_no_live_buffer() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let _server = serve(&bus, false);
        let client = bus.connect();
        assert_eq!(zbus::block_on(live_buffer(&client)), Ok(None));
    }

    #[test]
    fn no_call_starts_the_daemon() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let client = bus.connect();
        zbus::block_on(async {
            assert!(live_buffer(&client).await.is_err());
            assert!(save_last(&client, 30).await.is_err());
            assert!(change_source(&client).await.is_err());
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!bus.activated().exists(), "a call activated the daemon");
    }
}
