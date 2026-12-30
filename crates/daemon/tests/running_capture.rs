//! What a running capture leaves behind (#145): the portal session, against
//! a fake ScreenCast portal on a private bus, and the state after a crash.
//! ashpd only knows the session bus of the environment, so these tests run
//! again in a process of their own that has the private bus there. No test
//! reaches the user's portal.

#[path = "../../capture/tests/common/mod.rs"]
mod common;
mod support;

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use furikaerukoto_capture::portal::open_screencast;
use furikaerukoto_capture::wake_phrase::LoadError;
use furikaerukoto_core::config::Config;
use furikaerukoto_core::recorder::Recorder;
use furikaerukoto_core::status::{RETRY_HINT, State};
use furikaerukoto_daemon::recorder::{CaptureRecorder, PickError, Picked, Setup, Sources};
use furikaerukoto_daemon::{APP_BUS_NAME, follow_app, save_and_signal, serve};
use support::PrivateBus;
use zbus::message::Header;
use zbus::wire::{OwnedObjectPath, Variant};

const PORTAL: &str = "/org/freedesktop/portal/desktop";
type Options = HashMap<String, zbus::OwnedVariant>;

/// Set in the process of its own; the address of the private bus, if it has
/// one.
const OWN_PROCESS: &str = "FURIKAERUKOTO_TEST_OWN_PROCESS";

fn is_own_process() -> bool {
    std::env::var_os(OWN_PROCESS).is_some()
}

/// `test` alone, in a process of its own.
fn own_process(test: impl Fn(), bus: &str) -> Command {
    let (_, name) = std::any::type_name_of_val(&test).split_once("::").unwrap();
    let mut own = Command::new(std::env::current_exe().unwrap());
    own.args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(OWN_PROCESS, bus);
    own
}

/// Fails if the test in `child` fails or hangs.
fn expect_success(mut child: Child) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("it hangs");
        }
        sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
}

/// Runs `body`, the body of `test`, in a process of its own whose session bus
/// has a fake portal.
fn with_portal(test: impl Fn(), body: impl FnOnce(&FakePortal)) {
    if is_own_process() {
        return body(&FakePortal::serve());
    }
    let bus = PrivateBus::require();
    let mut own = own_process(test, bus.address());
    own.env("DBUS_SESSION_BUS_ADDRESS", bus.address());
    expect_success(own.spawn().unwrap());
}

/// The sessions of the fake portal that are open, by path.
type Sessions = Arc<Mutex<Vec<String>>>;

/// A nonzero Start response cancels or refuses the pick. The portal
/// receives Close for those sessions but never replies.
#[derive(Default)]
struct FailedPicks {
    response: AtomicU32,
    closes: AtomicUsize,
}

/// Grants every screen cast at once unless told to fail the pick.
struct FakePortal {
    sessions: Sessions,
    failures: Arc<FailedPicks>,
    conn: zbus::Connection,
}

impl FakePortal {
    /// On the private bus only, whatever the session bus is, and never in the
    /// place of another portal.
    fn serve() -> Self {
        let sessions = Sessions::default();
        let failures = Arc::new(FailedPicks::default());
        let cast = ScreenCastPortal(Arc::clone(&sessions), Arc::clone(&failures));
        let bus = std::env::var(OWN_PROCESS).unwrap();
        assert_eq!(std::env::var("DBUS_SESSION_BUS_ADDRESS"), Ok(bus.clone()));
        let conn = zbus::block_on(async {
            zbus::connection::Builder::address(bus.as_str())
                .replace_existing_names(false)
                .name("org.freedesktop.portal.Desktop")
                .serve_at(PORTAL, Registry)
                .serve_at(PORTAL, cast)
                .build()
                .await
                .unwrap()
        });
        Self {
            sessions,
            failures,
            conn,
        }
    }

    fn open_sessions(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    fn wait_for_sessions(&self, n: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.open_sessions() != n {
            assert!(Instant::now() < deadline, "{} open", self.open_sessions());
            sleep(Duration::from_millis(5));
        }
    }

    /// Hangs in every `Close` until the guard is dropped.
    fn hang(&self) -> MutexGuard<'_, Vec<String>> {
        self.sessions.lock().unwrap()
    }
}

struct Registry;

#[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
impl Registry {
    fn register(&self, _app_id: String, _options: Options) {}
}

struct ScreenCastPortal(Sessions, Arc<FailedPicks>);

/// Answers the request of `options` with `results`.
async fn respond(
    conn: &zbus::Connection,
    header: &Header<'_>,
    options: &Options,
    response: u32,
    results: HashMap<&str, Variant<'_>>,
) -> OwnedObjectPath {
    let path = handle(header, options, "request", "handle_token");
    let to = header.sender().unwrap().to_owned();
    let interface = "org.freedesktop.portal.Request";
    conn.emit_signal(Some(to), &path, interface, "Response", &(response, results))
        .await
        .unwrap();
    path
}

/// The path the portal gives an object of the caller.
fn handle(header: &Header<'_>, options: &Options, kind: &str, token: &str) -> OwnedObjectPath {
    let sender = header.sender().unwrap().trim_start_matches(':');
    let token: &str = options[token].downcast_ref().unwrap();
    let path = format!("{PORTAL}/{kind}/{}/{token}", sender.replace('.', "_"));
    path.try_into().unwrap()
}

#[zbus::interface(name = "org.freedesktop.portal.ScreenCast")]
impl ScreenCastPortal {
    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> OwnedObjectPath {
        let path = handle(&header, &options, "session", "session_handle_token");
        if self.1.response.load(Ordering::SeqCst) == 0 {
            let session = Session(path.to_string(), Arc::clone(&self.0));
            conn.object_server().at(&path, session).await.unwrap();
        } else {
            let session = StuckSession(Arc::clone(&self.1));
            conn.object_server().at(&path, session).await.unwrap();
        }
        self.0.lock().unwrap().push(path.to_string());
        let results = HashMap::from([("session_handle", Variant::from(path.as_str()))]);
        respond(conn, &header, &options, 0, results).await
    }

    async fn select_sources(
        &self,
        _session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> OwnedObjectPath {
        respond(conn, &header, &options, 0, HashMap::new()).await
    }

    async fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> OwnedObjectPath {
        let response = self.1.response.load(Ordering::SeqCst);
        if response != 0 {
            return respond(conn, &header, &options, response, HashMap::new()).await;
        }
        let streams = vec![(42u32, HashMap::<String, Variant<'_>>::new())];
        let results = HashMap::from([("streams", Variant::from(streams))]);
        respond(conn, &header, &options, 0, results).await
    }

    fn open_pipe_wire_remote(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
    ) -> zbus::wire::OwnedFd {
        OwnedFd::from(std::fs::File::open("/dev/null").unwrap()).into()
    }
}

struct StuckSession(Arc<FailedPicks>);

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl StuckSession {
    async fn close(&self) {
        self.0.closes.fetch_add(1, Ordering::SeqCst);
        std::future::pending().await
    }
}

/// An open session: its path, and all of them.
struct Session(String, Sessions);

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl Session {
    /// Takes a moment, so a test notices who doesn't wait for it.
    fn close(&self) {
        sleep(Duration::from_millis(300));
        self.1.lock().unwrap().retain(|path| *path != self.0);
    }
}

#[test]
fn a_dropped_screen_cast_closes_its_session() {
    with_portal(a_dropped_screen_cast_closes_its_session, |portal| {
        let kept = open_screencast(None).unwrap();
        let dropped = open_screencast(None).unwrap();
        assert_eq!(portal.open_sessions(), 2);
        drop(dropped);
        portal.wait_for_sessions(1);

        // This one has closed it when it returns.
        kept.close(Duration::from_secs(10));
        assert_eq!(portal.open_sessions(), 0);
    });
}

#[test]
fn a_portal_that_hangs_or_is_gone_holds_nobody_up() {
    let name = a_portal_that_hangs_or_is_gone_holds_nobody_up;
    with_portal(name, |portal| {
        let casts = [(); 4].map(|()| open_screencast(None).unwrap());
        let [dropped, closed, dropped_later, closed_later] = casts;

        let hanging = portal.hang();
        let start = Instant::now();
        drop(dropped);
        assert!(start.elapsed() < Duration::from_millis(500), "drop waits");
        closed.close(Duration::from_millis(500));
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(500), "gave up at {took:?}");
        assert!(took < Duration::from_secs(3), "close took {took:?}");
        // Both are still closed once the portal is back.
        drop(hanging);
        portal.wait_for_sessions(2);

        zbus::block_on(portal.conn.release_name("org.freedesktop.portal.Desktop")).unwrap();
        let start = Instant::now();
        drop(dropped_later);
        closed_later.close(Duration::from_secs(10));
        assert!(start.elapsed() < Duration::from_secs(3), "no portal");
    });
}

/// Test video for `frames` frames, without sound.
fn setup(frames: Option<u32>) -> Setup {
    let mut config = Config::default();
    config.video.bitrate_kbps = 1000;
    config.audio.system = false;
    config.audio.microphone = false;
    Setup {
        config,
        clip_dir: std::env::temp_dir().join("furikaerukoto-no-clips"),
        sources: Sources::Test {
            width: 320,
            height: 180,
            frames,
        },
        token_file: None,
    }
}

fn pick() -> Result<Picked, PickError> {
    let cast = open_screencast(None).unwrap();
    Ok(Picked {
        source: cast.source.clone(),
        cast: Some(cast),
    })
}

/// Records the picked screen of the fake portal.
fn recording(portal: &FakePortal, frames: Option<u32>) -> CaptureRecorder {
    let recorder = CaptureRecorder::new(move || Ok(setup(frames)));
    recorder.change_source().unwrap();
    assert_eq!(state(&recorder), State::Recording);
    assert_eq!(portal.open_sessions(), 1);
    recorder
}

fn state(recorder: &CaptureRecorder) -> State {
    recorder.status().status.state()
}

// Portal Response codes for cancellation and refusal, in that order so
// the second request also checks that the first released the picker.
const FAILED_PICKS: [(u32, &str); 2] = [
    (1, "Portal request was cancelled"),
    (2, "the portal refused without a reason"),
];
const PICK_LIMIT: Duration = Duration::from_secs(4);

#[test]
fn a_stuck_close_does_not_hide_the_start_error() {
    with_portal(a_stuck_close_does_not_hide_the_start_error, |portal| {
        let recorder = CaptureRecorder::new(|| {
            let mut setup = setup(None);
            setup.sources = Sources::Desktop;
            Ok(setup)
        });
        for (response, reason) in FAILED_PICKS {
            portal.failures.response.store(response, Ordering::SeqCst);
            recorder.start();
            let deadline = Instant::now() + PICK_LIMIT;
            while state(&recorder) == State::Starting {
                assert!(Instant::now() < deadline, "still starting after {reason}");
                sleep(Duration::from_millis(10));
            }
            let status = recorder.status().status;
            assert_eq!(status.state(), State::Error);
            assert!(status.last_error().contains(reason), "{status:?}");
            assert!(status.last_error().ends_with(RETRY_HINT));
        }
        assert_eq!(portal.failures.closes.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn a_stuck_close_does_not_hold_up_change_source() {
    with_portal(a_stuck_close_does_not_hold_up_change_source, |portal| {
        let recorder = recording(portal, None);
        for (response, reason) in FAILED_PICKS {
            portal.failures.response.store(response, Ordering::SeqCst);
            let before = recorder.status().buffered;
            // The D-Bus method returns immediately. Its worker must return too.
            let (send, receive) = std::sync::mpsc::channel();
            let changing = recorder.clone();
            std::thread::spawn(move || send.send(changing.change_source()).unwrap());
            let result = receive.recv_timeout(PICK_LIMIT).expect("picker stuck");
            if response == 1 {
                assert_eq!(result, Ok(()));
            } else {
                assert!(result.unwrap_err().contains(reason));
            }
            assert_eq!(state(&recorder), State::Recording);
            assert!(recorder.status().buffered > before);
        }
        assert_eq!(portal.failures.closes.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn a_stop_closes_the_session() {
    with_portal(a_stop_closes_the_session, |portal| {
        let recorder = recording(portal, None);
        assert!(recorder.registered().is_some());
        recorder.stop();
        portal.wait_for_sessions(0);
        assert!(recorder.registered().is_none());

        // Before the exit: closed when it returns.
        let recorder = recording(portal, None);
        recorder.stop_and_wait();
        assert_eq!(portal.open_sessions(), 0);
    });
}

#[test]
fn a_portal_that_hangs_does_not_hold_up_a_stop_or_the_exit() {
    let name = a_portal_that_hangs_does_not_hold_up_a_stop_or_the_exit;
    with_portal(name, |portal| {
        let paused = recording(portal, None);
        let hanging = portal.hang();
        let start = Instant::now();
        paused.stop();
        assert_eq!(state(&paused), State::Idle);
        assert!(start.elapsed() < Duration::from_secs(1), "stop waits");
        drop(hanging);
        portal.wait_for_sessions(0);

        let quitting = recording(portal, None);
        let _hanging = portal.hang();
        let start = Instant::now();
        quitting.stop_and_wait();
        assert!(start.elapsed() < Duration::from_secs(5), "the exit waits");
    });
}

#[test]
fn a_capture_that_dies_closes_the_session() {
    with_portal(a_capture_that_dies_closes_the_session, |portal| {
        let recorder = recording(portal, Some(30));
        let deadline = Instant::now() + Duration::from_secs(15);
        while state(&recorder) != State::Error {
            assert!(Instant::now() < deadline, "never went to error");
            sleep(Duration::from_millis(20));
        }
        portal.wait_for_sessions(0);
    });
}

/// ADR 0029: the old session stays until the new screen is picked.
#[test]
fn a_change_of_screen_closes_the_old_session_only() {
    with_portal(a_change_of_screen_closes_the_old_session_only, |portal| {
        let at_setup = Arc::new(Mutex::new(Vec::new()));
        let (seen, sessions) = (Arc::clone(&at_setup), Arc::clone(&portal.sessions));
        let recorder = CaptureRecorder::new(move || {
            seen.lock().unwrap().push(sessions.lock().unwrap().len());
            Ok(setup(None))
        });
        recorder.change_source().unwrap();
        let old = portal.sessions.lock().unwrap().clone();
        let sessions = Arc::clone(&portal.sessions);
        recorder.pick_with(move || {
            let picked = pick();
            assert_eq!(sessions.lock().unwrap().len(), 2);
            picked
        });
        assert_eq!(recorder.change_source(), Ok(()));
        assert_eq!(state(&recorder), State::Recording);
        assert_eq!(portal.open_sessions(), 1);
        assert_ne!(*portal.sessions.lock().unwrap(), old);
        // Read before each picker and for each start. The old session is
        // closed before the new start.
        assert_eq!(*at_setup.lock().unwrap(), [0, 1, 1, 1]);
    });
}

#[test]
fn a_screen_that_is_not_recorded_after_all_closes_its_session() {
    let name = a_screen_that_is_not_recorded_after_all_closes_its_session;
    with_portal(name, |portal| {
        // The change reads the setup before the picker and for the start.
        let calls = AtomicUsize::new(0);
        let fails = CaptureRecorder::new(move || match calls.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(setup(None)),
            _ => Err("invalid config".into()),
        });
        fails.change_source().unwrap();
        assert_eq!(state(&fails), State::Error);
        portal.wait_for_sessions(0);

        // Stopped during the start.
        let stopped = Arc::new(OnceLock::<CaptureRecorder>::new());
        let (calls, stop) = (AtomicUsize::new(0), Arc::clone(&stopped));
        let recorder = stopped.get_or_init(|| {
            CaptureRecorder::new(move || {
                if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                    stop.wait().stop();
                }
                Ok(setup(None))
            })
        });
        recorder.change_source().unwrap();
        assert_eq!(state(recorder), State::Idle);
        portal.wait_for_sessions(0);

        // Stopped while the picker was open.
        let stop = recorder.clone();
        recorder.pick_with(move || {
            let picked = pick();
            stop.stop();
            picked
        });
        recorder.change_source().unwrap();
        assert_eq!(state(recorder), State::Idle);
        portal.wait_for_sessions(0);
    });
}

/// ADR 0016: the daemon can inherit a pipe whose reader has gone away.
#[test]
fn broken_stderr_allows_recording_saving_and_exit_with_the_app() {
    if !is_own_process() {
        let bus = PrivateBus::require();
        let mut own = own_process(
            broken_stderr_allows_recording_saving_and_exit_with_the_app,
            bus.address(),
        );
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        expect_success(own.stderr(writer).spawn().unwrap());
        return;
    }

    let address = std::env::var(OWN_PROCESS).unwrap();
    let connect = || zbus::connection::Builder::address(address.as_str());
    let app = zbus::block_on(connect().name(APP_BUS_NAME).build()).unwrap();
    let clips = common::TempDir::new("broken-log");
    let mut setup = setup(None);
    setup.clip_dir = clips.path().to_owned();
    setup.config.wake_phrase.enabled = true; // No microphone: logs during setup.
    let recorder = Arc::new(CaptureRecorder::new(move || Ok(setup.clone())));
    recorder.listen_with(|_| Err(LoadError::NoModel("not asked".into())), || {});
    let conn = zbus::block_on(serve(connect(), Arc::clone(&recorder))).unwrap();
    let (watch, watched) = (conn.clone(), Arc::clone(&recorder));
    let (exit, exited) = std::sync::mpsc::channel();
    let limit = Duration::from_secs(10);
    std::thread::spawn(move || {
        follow_app(&watch, &watched, limit, move || exit.send(()).unwrap()).unwrap();
    });

    recorder.start_and_wait();
    let deadline = Instant::now() + limit;
    while recorder.status().buffered < Duration::from_secs(1) {
        assert_eq!(state(&recorder), State::Recording);
        assert!(Instant::now() < deadline, "buffer did not fill");
        sleep(Duration::from_millis(20));
    }
    let path = zbus::block_on(save_and_signal::<CaptureRecorder>(&conn)).unwrap();
    assert!(common::probe(path.as_ref()).duration > 0);
    assert_eq!(state(&recorder), State::Recording);

    drop(app);
    exited.recv_timeout(limit).expect("daemon did not exit");
    assert_eq!(state(&recorder), State::Idle);
}
