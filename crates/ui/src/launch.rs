//! How the app gets a daemon running (ADR 0016): D-Bus activation through
//! `Start()` first, so systemd starts the unit. When activation fails, the
//! app runs `furikaerukoto-daemon` itself and says so in the tray.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zbus::Connection;

use crate::app_bus;
use crate::dbus::BUS_NAME;

/// How long a daemon the app started may take to own its bus name.
pub const OWN_NAME_TIMEOUT: Duration = Duration::from_secs(10);

/// Why `Start()` failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// The bus could not activate the daemon; the bus's message.
    Activation(String),
    /// Anything else, the daemon's own errors included.
    Other(String),
}

/// What [`start`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `Start()` reached a daemon (systemd's, or one the app started before).
    Started,
    /// systemd could not start it; the app runs it itself. The short reason
    /// for the tray, and the child to reap.
    Unsupervised { reason: String, child: ChildHandle },
    /// Neither worked; why, short.
    Failed(String),
}

/// A daemon the app started, compared by process id only.
#[derive(Debug)]
pub struct ChildHandle(pub Child);

impl PartialEq for ChildHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0.id() == other.0.id()
    }
}

impl Eq for ChildHandle {}

/// Prefix dbus-broker puts on every activation failure (ADR 0016).
const BROKER_ACTIVATION: &str = "Could not activate remote peer";

/// The D-Bus error name and message, however zbus wrapped them.
fn name_and_message(e: &zbus::Error) -> Option<(String, String)> {
    use zbus::DBusError;
    match e {
        zbus::Error::MethodError(name, message, _) => {
            Some((name.to_string(), message.clone().unwrap_or_default()))
        }
        zbus::Error::FDO(e) => Some((
            e.name().to_string(),
            e.description().unwrap_or_default().to_owned(),
        )),
        _ => None,
    }
}

/// Sorts a failed `Start()` call.
#[must_use]
pub fn classify(e: &zbus::Error) -> StartError {
    let Some((name, message)) = name_and_message(e) else {
        return StartError::Other(e.to_string());
    };
    let activation = name.starts_with("org.freedesktop.DBus.Error.Spawn.")
        || name == "org.freedesktop.DBus.Error.ServiceUnknown"
        || (name == "org.freedesktop.DBus.Error.NameHasNoOwner"
            && message.starts_with(BROKER_ACTIVATION));
    let text = if message.is_empty() { name } else { message };
    if activation {
        StartError::Activation(text)
    } else {
        StartError::Other(text)
    }
}

/// The activation error, short enough for the tray.
#[must_use]
pub fn short_reason(activation: &str) -> String {
    if activation.starts_with(BROKER_ACTIVATION) {
        // dbus-broker: `…: startup job failed` (a dependency such as
        // graphical-session.target) or `…: unit failed` (skipped by a
        // condition, or crashed).
        if activation.ends_with("startup job failed") {
            return "systemd's start job failed (graphical-session.target not active?)".into();
        }
        if activation.ends_with("unit failed") {
            return "the systemd unit did not start (no WAYLAND_DISPLAY in systemd?)".into();
        }
    }
    activation.to_owned()
}

/// The `furikaerukoto-daemon` installed next to `app`, the app's own
/// executable.
#[must_use]
pub fn daemon_program(app: Option<PathBuf>) -> PathBuf {
    const DAEMON: &str = "furikaerukoto-daemon";
    app.and_then(|app| app.parent().map(|dir| dir.join(DAEMON)))
        .unwrap_or_else(|| PathBuf::from(DAEMON))
}

/// How often [`wait_for_daemon`] looks.
const POLL: Duration = Duration::from_millis(100);

/// Waits until someone owns the daemon's bus name, or `child` exits, or
/// `timeout` passes.
///
/// # Errors
/// Why the daemon did not come up, short.
pub fn wait_for_daemon(
    conn: &Connection,
    child: &mut Child,
    timeout: Duration,
) -> Result<(), String> {
    let dbus = zbus::block_on(zbus::fdo::DBusProxy::new(conn))
        .map_err(|e| format!("cannot watch the bus: {e}"))?;
    let name = zbus::names::BusName::try_from(BUS_NAME).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        if zbus::block_on(dbus.name_has_owner(name.clone())).unwrap_or(false) {
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Err(format!("the daemon exited ({status})")),
            Ok(None) => {}
            Err(e) => return Err(format!("cannot watch the daemon: {e}")),
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "the daemon did not appear on the bus within {} s",
                timeout.as_secs_f32()
            ));
        }
        std::thread::sleep(POLL);
    }
}

/// Gets a daemon recording: `Start()`, and on an activation error
/// `spawn` plus [`wait_for_daemon`].
pub fn start_with(
    conn: &Connection,
    spawn: impl FnOnce() -> std::io::Result<Child>,
    timeout: Duration,
) -> Outcome {
    let activation = match zbus::block_on(app_bus::start_recording(conn)) {
        Ok(()) => return Outcome::Started,
        Err(e) => match classify(&e) {
            StartError::Activation(message) => message,
            StartError::Other(message) => return Outcome::Failed(message),
        },
    };
    eprintln!("furikaerukoto-ui: systemd could not start the daemon: {activation}");
    let mut child = match spawn() {
        Ok(child) => child,
        Err(e) => return Outcome::Failed(format!("cannot run furikaerukoto-daemon: {e}")),
    };
    match wait_for_daemon(conn, &mut child, timeout) {
        Ok(()) => Outcome::Unsupervised {
            reason: short_reason(&activation),
            child: ChildHandle(child),
        },
        Err(reason) => {
            let _ = child.kill();
            let _ = child.wait();
            Outcome::Failed(reason)
        }
    }
}

/// [`start_with`] for the real daemon next to the app.
pub fn start(conn: &Connection) -> Outcome {
    let program = daemon_program(std::env::current_exe().ok());
    start_with(
        conn,
        || Command::new(&program).stdin(Stdio::null()).spawn(),
        OWN_NAME_TIMEOUT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bus::PrivateBus;
    use zbus::message::Message;
    use zbus::names::OwnedErrorName;

    fn method_error(name: &str, message: &str) -> zbus::Error {
        let call = Message::method_call(crate::dbus::OBJECT_PATH, "Start")
            .build(&())
            .unwrap();
        zbus::Error::MethodError(
            OwnedErrorName::try_from(name).unwrap(),
            Some(message.to_owned()),
            call,
        )
    }

    #[test]
    fn dbus_broker_activation_failures_are_activation_errors() {
        // Measured on Cutefish, 2026-12-20 (ADR 0016).
        for message in [
            "Could not activate remote peer 'fyi.yoroi.Furikaerukoto': startup job failed",
            "Could not activate remote peer 'fyi.yoroi.Furikaerukoto': unit failed",
        ] {
            let e = method_error("org.freedesktop.DBus.Error.NameHasNoOwner", message);
            assert_eq!(classify(&e), StartError::Activation(message.to_owned()));
        }
    }

    #[test]
    fn dbus_daemon_spawn_failures_and_unknown_services_are_activation_errors() {
        for name in [
            "org.freedesktop.DBus.Error.Spawn.ChildExited",
            "org.freedesktop.DBus.Error.Spawn.ExecFailed",
            "org.freedesktop.DBus.Error.ServiceUnknown",
        ] {
            let e = method_error(name, "no luck");
            assert!(matches!(classify(&e), StartError::Activation(_)), "{name}");
        }
    }

    #[test]
    fn the_daemons_own_errors_are_not_activation_errors() {
        let e = method_error("fyi.yoroi.Furikaerukoto1.Error.Failed", "portal refused");
        assert_eq!(classify(&e), StartError::Other("portal refused".into()));
        let plain = method_error(
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            "Name has no owner",
        );
        assert!(matches!(classify(&plain), StartError::Other(_)));
    }

    #[test]
    fn short_reasons_name_what_systemd_did() {
        assert_eq!(
            short_reason("Could not activate remote peer 'x': startup job failed"),
            "systemd's start job failed (graphical-session.target not active?)"
        );
        assert_eq!(
            short_reason("Could not activate remote peer 'x': unit failed"),
            "the systemd unit did not start (no WAYLAND_DISPLAY in systemd?)"
        );
        assert_eq!(
            short_reason("The name is not activatable"),
            "The name is not activatable"
        );
    }

    #[test]
    fn the_daemon_is_found_next_to_the_app() {
        assert_eq!(
            daemon_program(Some(PathBuf::from("/usr/bin/furikaerukoto-ui"))),
            PathBuf::from("/usr/bin/furikaerukoto-daemon")
        );
        assert_eq!(daemon_program(None), PathBuf::from("furikaerukoto-daemon"));
    }

    /// The test bus "activates" by running a script that exits 1, which
    /// `dbus-daemon` reports as `Spawn.ChildExited`.
    #[test]
    fn a_failed_activation_starts_the_daemon_and_says_why() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let conn = bus.connect();
        let address = bus.address.clone();
        let mut owner = None;
        let outcome = start_with(
            &conn,
            || {
                // Stands in for the daemon: owns the name, then idles.
                owner = Some(
                    zbus::block_on(
                        zbus::connection::Builder::address(address.as_str())
                            .name(BUS_NAME)
                            .build(),
                    )
                    .unwrap(),
                );
                Command::new("sleep").arg("30").spawn()
            },
            Duration::from_secs(5),
        );
        let Outcome::Unsupervised { reason, mut child } = outcome else {
            panic!("expected the app to start the daemon: {outcome:?}");
        };
        // dbus-daemon's wording passes through unshortened.
        assert!(reason.contains("exited"), "{reason}");
        let _ = child.0.kill();
        let _ = child.0.wait();
    }

    #[test]
    fn a_daemon_that_exits_at_once_is_a_failure() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let outcome = start_with(
            &bus.connect(),
            || Command::new("false").spawn(),
            Duration::from_secs(5),
        );
        let Outcome::Failed(reason) = outcome else {
            panic!("expected a failure: {outcome:?}");
        };
        assert!(reason.contains("exited"), "{reason}");
    }

    #[test]
    fn a_daemon_that_cannot_run_is_a_failure() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let outcome = start_with(
            &bus.connect(),
            || Command::new("/nonexistent/furikaerukoto-daemon").spawn(),
            Duration::from_secs(5),
        );
        let Outcome::Failed(reason) = outcome else {
            panic!("expected a failure: {outcome:?}");
        };
        assert!(reason.contains("cannot run"), "{reason}");
    }

    #[test]
    fn a_daemon_that_never_owns_its_name_times_out() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let outcome = start_with(
            &bus.connect(),
            || Command::new("sleep").arg("30").spawn(),
            Duration::from_millis(300),
        );
        let Outcome::Failed(reason) = outcome else {
            panic!("expected a failure: {outcome:?}");
        };
        assert!(reason.contains("did not appear"), "{reason}");
    }

    /// The daemon's `Start`, remembered.
    struct Fake(std::sync::Arc<std::sync::atomic::AtomicBool>);

    #[zbus::interface(name = "fyi.yoroi.Furikaerukoto1")]
    impl Fake {
        fn start(&self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Against a served daemon: no spawn.
    #[test]
    fn a_running_daemon_is_just_started() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let called = std::sync::Arc::default();
        let _daemon = zbus::block_on(
            zbus::connection::Builder::address(bus.address.as_str())
                .name(BUS_NAME)
                .serve_at(
                    crate::dbus::OBJECT_PATH,
                    Fake(std::sync::Arc::clone(&called)),
                )
                .build(),
        )
        .unwrap();
        let outcome = start_with(
            &bus.connect(),
            || panic!("spawned although the daemon runs"),
            Duration::from_secs(5),
        );
        assert_eq!(outcome, Outcome::Started);
        assert!(called.load(std::sync::atomic::Ordering::SeqCst));
    }
}
