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
    use std::sync::mpsc;

    use furikaerukoto_core::config::Codec;
    use furikaerukoto_core::levels::Levels;
    use furikaerukoto_core::recorder::{LiveBuffer, SaveError};
    use zbus::Variant;

    use super::*;
    use crate::model::Event;
    use crate::test_bus::PrivateBus;
    use crate::test_daemon::{FakeRecorder, TestDaemon, events};

    const TIMEOUT: Duration = Duration::from_secs(10);

    fn buffer() -> LiveBuffer {
        LiveBuffer {
            window: Duration::from_secs(90),
            codec: Codec::Hevc,
            size: Some((2560, 1440)),
            framerate: 60,
            clip_dir: "/clips".into(),
            levels: Levels {
                first: 7,
                tracks: vec![("system", vec![1, 2, 3]), ("microphone", vec![4, 5, 6])],
            },
        }
    }

    /// [`buffer`], as the window reads it.
    fn live() -> Live {
        Live {
            window_seconds: 90,
            codec: "hevc".into(),
            height: Some(1440),
            framerate: 60,
            directory: "/clips".into(),
            level_start: 7,
            level_milliseconds: 100,
            system: Some(vec![1, 2, 3]),
            microphone: Some(vec![4, 5, 6]),
        }
    }

    #[test]
    fn reads_the_live_buffer() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let daemon = TestDaemon::serve(&bus, FakeRecorder::recording(60.0, 1));
        let client = bus.connect();
        let read = |buffer| {
            *daemon.recorder.live.lock().unwrap() = buffer;
            zbus::block_on(live_buffer(&client))
        };
        assert_eq!(read(Some(buffer())), Ok(Some(live())));

        // Before the encoder has reported the size, and without audio.
        let early = LiveBuffer {
            codec: Codec::H264,
            size: None,
            levels: Levels {
                first: 7,
                tracks: Vec::new(),
            },
            ..buffer()
        };
        assert_eq!(
            read(Some(early)),
            Ok(Some(Live {
                codec: "h264".into(),
                height: None,
                system: None,
                microphone: None,
                ..live()
            }))
        );

        // Nothing is recorded.
        assert_eq!(read(None), Ok(None));
    }

    /// A newer daemon; the real one's reply with an entry added.
    #[test]
    fn unknown_entries_are_skipped() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let daemon = TestDaemon::serve(&bus, FakeRecorder::recording(60.0, 1));
        *daemon.recorder.live.lock().unwrap() = Some(buffer());
        let client = bus.connect();
        let mut reply: HashMap<String, OwnedVariant> =
            zbus::block_on(async { proxy(&client).await?.call("LiveBuffer", &()).await }).unwrap();
        let new = OwnedVariant::try_from(Variant::from(true)).unwrap();
        reply.insert("something_new".to_owned(), new);
        assert_eq!(live_from_dict(reply), Some(live()));
    }

    #[test]
    fn saves_the_last_seconds() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let daemon = TestDaemon::serve(&bus, FakeRecorder::recording(60.0, 1));
        let client = bus.connect();
        let save = |result| {
            daemon.recorder.will_save(result);
            zbus::block_on(save_last(&client, 30))
        };
        assert_eq!(
            save(Ok("/clips/short.mp4".into())),
            Ok("/clips/short.mp4".to_owned())
        );
        assert_eq!(
            *daemon.recorder.spans.lock().unwrap(),
            [Duration::from_secs(30)]
        );
        assert_eq!(
            save(Err(SaveError::Failed("disk full".into()))),
            Err("disk full".to_owned())
        );
    }

    #[test]
    fn asks_for_another_screen_and_hears_why_it_failed() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let daemon = TestDaemon::serve(&bus, FakeRecorder::recording(60.0, 1));
        let (picker, pick) = mpsc::channel();
        *daemon.recorder.pick.lock().unwrap() = Some(pick);
        let rx = events(&bus);
        let first = rx.recv_timeout(TIMEOUT).expect("an event");
        assert!(matches!(first, Event::Snapshot(_)), "{first:?}");

        // Returns while the picker is open. On a thread: a daemon that waits
        // for the picker would hang the test.
        let client = bus.connect();
        let (tx, called) = mpsc::channel();
        std::thread::spawn(move || tx.send(zbus::block_on(change_source(&client))));
        let result = called.recv_timeout(TIMEOUT).expect("a reply");
        assert_eq!(result, Ok(()));
        picker.send(Err("no portal".into())).unwrap();
        assert_eq!(
            rx.recv_timeout(TIMEOUT).expect("an event"),
            Event::SourceChangeFailed("no portal".into())
        );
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
