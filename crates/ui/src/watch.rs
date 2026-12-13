//! The D-Bus side of the window: follows the daemon and calls `Save`.
//!
//! Reads never start the daemon: `GetAll` goes out with `NO_AUTO_START`
//! (ADR 0006), and a missing daemon becomes [`Event::DaemonGone`]. Changes
//! arrive as signals; the only re-reads are after the daemon (re)appears on
//! the bus, invalidates a property, or changes one while the window has no
//! snapshot. [`Follower`] decides; this module only does the I/O.

use std::future::poll_fn;
use std::pin::Pin;

use zbus::export::futures_core::Stream;
use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream, fdo, proxy};

use crate::dbus::{
    BUS, BUS_NAME, BUS_PATH, OBJECT_PATH, SAVE_TIMEOUT, describe_save_error, get_all_call,
};
use crate::follow::{Action, Follower};
use crate::model::Event;

#[proxy(
    interface = "fyi.yoroi.Furikaerukoto1",
    default_service = "fyi.yoroi.Furikaerukoto",
    default_path = "/fyi/yoroi/Furikaerukoto"
)]
trait Furikaerukoto {
    fn save(&self) -> zbus::Result<String>;
}

/// Calls `Save` on the session bus and returns the clip's path. Unlike the
/// reads, this call may start the daemon through D-Bus activation, as
/// `furikaerukoto save` does. It fails after [`SAVE_TIMEOUT`].
///
/// # Errors
///
/// A message for the user.
pub async fn save_on_session_bus() -> Result<String, String> {
    let conn = zbus::connection::Builder::session()
        .method_timeout(SAVE_TIMEOUT)
        .build()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    save(&conn).await
}

/// Calls `Save` on `conn`; see [`save_on_session_bus`].
///
/// # Errors
///
/// A message for the user.
pub async fn save(conn: &Connection) -> Result<String, String> {
    let proxy = FurikaerukotoProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|e| describe_save_error(&e))?;
    proxy.save().await.map_err(|e| describe_save_error(&e))
}

/// Follows the daemon until `send` returns `false` (the window is gone) or
/// the connection closes. Every change is passed to `send` as an [`Event`].
///
/// `GetAll` is sent as a plain message and its reply read from the same
/// stream as the signals, so [`Follower`] sees them in the order the bus
/// delivered them.
///
/// # Errors
///
/// If the match rules cannot be added or `GetAll` cannot be sent.
pub async fn watch(conn: &Connection, mut send: impl FnMut(Event) -> bool) -> zbus::Result<()> {
    // The stream exists before the rules and the first read, so nothing is
    // missed in between.
    let mut stream = MessageStream::from(conn);
    let dbus = fdo::DBusProxy::new(conn).await?;
    dbus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS)
            .path(BUS_PATH)
            .interface(BUS)
            .member("NameOwnerChanged")
            .arg(0, BUS_NAME)
            .build()?,
    )
    .await?;
    // `sender` with the well-known name: the bus routes broadcasts from the
    // name's current owner only. Signals sent straight to the window bypass
    // match rules; `classify` ignores those.
    dbus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS_NAME)
            .path(OBJECT_PATH)
            .build()?,
    )
    .await?;

    let mut follower = Follower::default();
    read(conn, &mut follower).await?;
    while let Some(message) = poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)).await {
        let Ok(message) = message else { continue };
        match follower.handle(&message) {
            None => {}
            Some(Action::Emit(event)) => {
                if !send(event) {
                    return Ok(());
                }
            }
            Some(Action::Read) => read(conn, &mut follower).await?,
        }
    }
    Ok(())
}

/// Sends a `GetAll` (with `NO_AUTO_START`) and tells `follower` its serial.
async fn read(conn: &Connection, follower: &mut Follower) -> zbus::Result<()> {
    let call = get_all_call()?;
    follower.reading(call.primary_header().serial_num());
    conn.send(&call).await
}

#[cfg(test)]
mod tests {
    //! Against a private `dbus-daemon`, never the user's session bus. Skipped
    //! with a note when `dbus-daemon` is missing (package `dbus`).

    use std::io::{BufRead, BufReader};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use zbus::object_server::SignalEmitter;

    use super::*;
    use crate::dbus::INTERFACE;
    use crate::model::{PropertyUpdate, Status};

    const TIMEOUT: Duration = Duration::from_secs(10);

    struct PrivateBus {
        child: Child,
        dir: PathBuf,
        address: String,
    }

    impl PrivateBus {
        /// A private bus whose service directory activates `fyi.yoroi.Furikaerukoto`
        /// by touching `activated` in its directory, or `None` without
        /// `dbus-daemon`.
        fn start() -> Option<Self> {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-ui-test-bus-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let services = dir.join("services");
            std::fs::create_dir_all(&services).expect("create bus dir");
            std::fs::write(
                services.join(format!("{BUS_NAME}.service")),
                format!(
                    "[D-BUS Service]\nName={BUS_NAME}\nExec=/bin/sh -c \"touch '{}'; exit 1\"\n",
                    dir.join("activated").display()
                ),
            )
            .expect("write activation file");
            let config = dir.join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={dir}</listen>
  <auth>EXTERNAL</auth>
  <servicedir>{services}</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                    dir = dir.display(),
                    services = services.display()
                ),
            )
            .expect("write bus config");
            let mut child = match Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--nopidfile", "--print-address=1"])
                .env_remove("DBUS_SESSION_BUS_ADDRESS")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
            {
                Ok(child) => child,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    eprintln!("dbus-daemon not found: skipping (install the `dbus` package)");
                    let _ = std::fs::remove_dir_all(&dir);
                    return None;
                }
                Err(e) => panic!("cannot start dbus-daemon: {e}"),
            };
            let mut line = String::new();
            BufReader::new(child.stdout.take().expect("stdout"))
                .read_line(&mut line)
                .expect("read bus address");
            let address = line.trim().to_owned();
            assert!(!address.is_empty(), "dbus-daemon printed no address");
            Some(Self {
                child,
                dir,
                address,
            })
        }

        fn activated(&self) -> PathBuf {
            self.dir.join("activated")
        }

        fn connect(&self) -> Connection {
            zbus::block_on(zbus::connection::Builder::address(self.address.as_str()).build())
                .expect("connect to private bus")
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Waits up to [`TIMEOUT`] for `path` to exist.
    fn wait_for(path: &Path) -> bool {
        let deadline = std::time::Instant::now() + TIMEOUT;
        while std::time::Instant::now() < deadline {
            if path.exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// A stand-in for the daemon with the same interface.
    struct FakeDaemon {
        status: Status,
    }

    #[zbus::interface(name = "fyi.yoroi.Furikaerukoto1")]
    impl FakeDaemon {
        #[zbus(property)]
        fn state(&self) -> String {
            self.status.state.clone()
        }
        #[zbus(property)]
        fn buffered_seconds(&self) -> f64 {
            self.status.buffered_seconds
        }
        #[zbus(property)]
        fn buffered_bytes(&self) -> u64 {
            self.status.buffered_bytes
        }
        #[zbus(property)]
        fn last_error(&self) -> String {
            self.status.last_error.clone()
        }
        #[zbus(signal)]
        async fn clip_saved(emitter: &SignalEmitter<'_>, path: &str) -> zbus::Result<()>;
    }

    fn starting() -> Status {
        Status {
            state: "starting".into(),
            buffered_seconds: 12.5,
            buffered_bytes: 2048,
            last_error: String::new(),
        }
    }

    fn start_fake(bus: &PrivateBus) -> Connection {
        zbus::block_on(
            zbus::connection::Builder::address(bus.address.as_str())
                .name(BUS_NAME)
                .serve_at(OBJECT_PATH, FakeDaemon { status: starting() })
                .build(),
        )
        .expect("start fake daemon")
    }

    #[test]
    fn reading_the_status_never_starts_the_daemon() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let conn = bus.connect();
        let watcher = conn.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = zbus::block_on(watch(&watcher, |event| tx.send(event).is_ok()));
        });
        assert_eq!(
            rx.recv_timeout(TIMEOUT).expect("an event"),
            Event::DaemonGone
        );
        std::thread::sleep(Duration::from_millis(300));
        assert!(!bus.activated().exists(), "GetAll activated the daemon");

        // Control: the same call without NO_AUTO_START does activate, so the
        // check above can see an activation.
        let _ = zbus::block_on(conn.call_method(
            Some(BUS_NAME),
            OBJECT_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(INTERFACE,),
        ));
        assert!(
            wait_for(&bus.activated()),
            "the control call did not activate"
        );
    }

    #[test]
    fn follows_the_daemon_coming_changing_and_going() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let client = bus.connect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = zbus::block_on(watch(&client, |event| tx.send(event).is_ok()));
        });
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");

        assert_eq!(next(), Event::DaemonGone);

        let daemon = start_fake(&bus);
        assert_eq!(next(), Event::Snapshot(starting()));

        zbus::block_on(async {
            let iface = daemon
                .object_server()
                .interface::<_, FakeDaemon>(OBJECT_PATH)
                .await
                .expect("served");
            iface.get_mut().await.status.state = "recording".into();
            iface
                .get()
                .await
                .state_changed(iface.signal_emitter())
                .await
                .expect("emit PropertiesChanged");
            FakeDaemon::clip_saved(iface.signal_emitter(), "/clips/a.mp4")
                .await
                .expect("emit ClipSaved");
        });
        assert_eq!(
            next(),
            Event::Changed(PropertyUpdate {
                state: Some("recording".into()),
                ..PropertyUpdate::default()
            })
        );
        assert_eq!(next(), Event::ClipSaved("/clips/a.mp4".into()));

        zbus::block_on(daemon.close()).expect("close fake daemon");
        assert_eq!(next(), Event::DaemonGone);
        assert!(!bus.activated().exists(), "the window activated the daemon");
    }
}
