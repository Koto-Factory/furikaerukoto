//! The `furikaerukoto` binary against the daemon's D-Bus service, served with
//! a fake recorder on a private bus. Every run gets an explicit
//! `DBUS_SESSION_BUS_ADDRESS`, so none can reach the user's session bus.

#[path = "../../daemon/tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use furikaerukoto_core::recorder::{Recorder, RecorderStatus, SaveError};
use furikaerukoto_core::status::Event;
use furikaerukoto_daemon::serve;
use support::PrivateBus;
use zbus::Connection;
use zbus::connection::Builder;

const CLI: &str = env!("CARGO_BIN_EXE_furikaerukoto");

/// A recorder whose snapshot and save result the test sets.
#[derive(Default)]
struct FakeRecorder {
    status: Mutex<RecorderStatus>,
    save_result: Mutex<Option<Result<PathBuf, SaveError>>>,
    starts: Arc<AtomicUsize>,
    stops: Arc<AtomicUsize>,
}

impl FakeRecorder {
    fn recording(seconds: f64, bytes: u64) -> Self {
        let r = Self::default();
        {
            let mut s = r.status.lock().unwrap();
            s.status.apply(Event::StartRequested).unwrap();
            s.status.apply(Event::CaptureStarted).unwrap();
            s.buffered = Duration::from_secs_f64(seconds);
            s.buffered_bytes = bytes;
        }
        r
    }

    fn failed(reason: &str) -> Self {
        let r = Self::default();
        {
            let mut s = r.status.lock().unwrap();
            s.status.apply(Event::StartRequested).unwrap();
            s.status.apply(Event::Failed(reason.into())).unwrap();
        }
        r
    }

    fn will_save(self, result: Result<PathBuf, SaveError>) -> Self {
        *self.save_result.lock().unwrap() = Some(result);
        self
    }
}

impl Recorder for FakeRecorder {
    fn status(&self) -> RecorderStatus {
        self.status.lock().unwrap().clone()
    }

    async fn save(&self) -> Result<PathBuf, SaveError> {
        self.save_result
            .lock()
            .unwrap()
            .clone()
            .expect("test did not set a save result")
    }

    async fn save_last(&self, _: std::time::Duration) -> Result<PathBuf, SaveError> {
        self.save().await
    }

    fn live_buffer(&self) -> Option<furikaerukoto_core::recorder::LiveBuffer> {
        None
    }

    fn start(&self) {
        self.starts.fetch_add(1, Ordering::SeqCst);
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }

    fn change_source(&self) -> Result<(), String> {
        Ok(())
    }
}

/// A private bus with the service on it. zbus serves the connection on its
/// own thread, so the test can block on the CLI.
struct Daemon {
    _conn: Connection,
    bus: PrivateBus,
}

impl Daemon {
    fn serve(recorder: FakeRecorder) -> Self {
        let bus = PrivateBus::require();
        let conn = zbus::block_on(serve(Builder::address(bus.address()), Arc::new(recorder)))
            .expect("serve on private bus");
        Self { _conn: conn, bus }
    }

    fn cli(&self, args: &[&str]) -> Output {
        cli(self.bus.address(), args)
    }
}

/// Runs the CLI on the bus at `address`, killing it after 10 s.
fn cli(address: &str, args: &[&str]) -> Output {
    let mut child = Command::new(CLI)
        .args(args)
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("still running after 10 s; stderr: {}", stderr(&out));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// An address where no bus listens.
fn no_bus() -> String {
    let dir = std::env::temp_dir().join(format!("furikaerukoto-cli-no-bus-{}", std::process::id()));
    format!("unix:path={}", dir.join("missing").display())
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn save_prints_the_clip_path() {
    let daemon =
        Daemon::serve(FakeRecorder::recording(30.0, 1000).will_save(Ok("/clips/clip.mp4".into())));
    let out = daemon.cli(&["save"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), "/clips/clip.mp4\n");
    assert_eq!(stderr(&out), "");
}

#[test]
fn save_while_not_recording_fails_with_the_daemons_message() {
    let daemon = Daemon::serve(FakeRecorder::default().will_save(Err(SaveError::NotRecording)));
    let out = daemon.cli(&["save"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    assert_eq!(stderr(&out), "furikaerukoto: recording is not running\n");
}

#[test]
fn failed_save_prints_the_reason() {
    let daemon = Daemon::serve(
        FakeRecorder::recording(30.0, 1000)
            .will_save(Err(SaveError::Failed("no space left on device".into()))),
    );
    let out = daemon.cli(&["save"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    assert_eq!(stderr(&out), "furikaerukoto: no space left on device\n");
}

#[test]
fn status_shows_state_buffer_and_memory() {
    let daemon = Daemon::serve(FakeRecorder::recording(30.0, 432_340_000));
    let out = daemon.cli(&["status"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        "state: recording\nbuffer: 30.0 s, 412.3 MiB\n"
    );
}

#[test]
fn status_shows_the_last_error() {
    let daemon = Daemon::serve(FakeRecorder::failed("portal refused"));
    let out = daemon.cli(&["status"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        "state: error\nbuffer: 0.0 s, 0 B\nerror: portal refused\n"
    );
}

#[test]
fn daemon_not_running_fails_with_a_clear_message() {
    // A bus without the daemon and without service files: nothing to
    // activate.
    let bus = PrivateBus::require();
    for command in ["save", "status"] {
        let out = cli(bus.address(), &[command]);
        assert_eq!(out.status.code(), Some(1), "{command}: {}", stderr(&out));
        assert_eq!(stdout(&out), "", "{command}");
        assert_eq!(
            stderr(&out),
            "furikaerukoto: the daemon is not running (fyi.yoroi.Furikaerukoto is not on the session bus)\n",
            "{command}"
        );
    }
}

/// `status` must not start the daemon, because a start begins recording
/// and may show the portal dialog; `save` may (ADR 0006).
#[test]
fn only_save_activates_the_daemon() {
    let marker = std::env::temp_dir().join(format!(
        "furikaerukoto-cli-activated-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);
    // The "daemon" only leaves a mark and fails, so the activation fails
    // at once (an exit status of 0 would make dbus-daemon wait 25 s).
    let bus =
        PrivateBus::with_activation(&format!("/bin/sh -c 'touch {}; exit 1'", marker.display()));

    let out = cli(bus.address(), &["status"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(
        stderr(&out),
        "furikaerukoto: the daemon is not running (fyi.yoroi.Furikaerukoto is not on the session bus)\n"
    );
    assert!(!marker.exists(), "status activated the daemon");

    let out = cli(bus.address(), &["save"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(marker.exists(), "save did not activate the daemon");
    let _ = std::fs::remove_file(&marker);
}

#[test]
fn no_session_bus_fails_with_a_message() {
    for command in ["save", "status"] {
        let out = cli(&no_bus(), &[command]);
        assert_eq!(out.status.code(), Some(1), "{command}: {}", stderr(&out));
        assert!(
            stderr(&out).starts_with("furikaerukoto: cannot connect to the session bus: "),
            "{command}: {}",
            stderr(&out)
        );
    }
}

#[test]
fn help_prints_usage_and_succeeds() {
    let out = cli(&no_bus(), &["--help"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(stdout(&out).starts_with("usage: furikaerukoto <command>"));
}

#[test]
fn usage_errors_exit_2_without_touching_the_bus() {
    for args in [&[][..], &["bogus"][..], &["save", "now"][..]] {
        let out = cli(&no_bus(), args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert_eq!(stdout(&out), "", "{args:?}");
        let err = stderr(&out);
        assert!(err.starts_with("furikaerukoto: "), "{args:?}: {err}");
        assert!(
            err.contains("usage: furikaerukoto <command>"),
            "{args:?}: {err}"
        );
    }
}

/// ADR 0014: `start` and `stop` call the daemon's `Start` and `Stop`.
#[test]
fn start_and_stop_call_the_daemon() {
    let recorder = FakeRecorder::default();
    let (starts, stops) = (Arc::clone(&recorder.starts), Arc::clone(&recorder.stops));
    let daemon = Daemon::serve(recorder);

    let out = daemon.cli(&["start"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!((stdout(&out).as_str(), stderr(&out).as_str()), ("", ""));
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    let out = daemon.cli(&["stop"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!((stdout(&out).as_str(), stderr(&out).as_str()), ("", ""));
    assert_eq!(stops.load(Ordering::SeqCst), 1);
}

/// `stop` never starts the daemon just to stop it; with no daemon there is
/// nothing recording, so it succeeds. `start` may activate it.
#[test]
fn stop_does_not_activate_the_daemon_and_succeeds_without_one() {
    let marker = std::env::temp_dir().join(format!(
        "furikaerukoto-cli-stop-activated-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);
    let bus =
        PrivateBus::with_activation(&format!("/bin/sh -c 'touch {}; exit 1'", marker.display()));

    let out = cli(bus.address(), &["stop"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(!marker.exists(), "stop activated the daemon");

    let out = cli(bus.address(), &["start"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(marker.exists(), "start did not activate the daemon");
    let _ = std::fs::remove_file(&marker);
}
