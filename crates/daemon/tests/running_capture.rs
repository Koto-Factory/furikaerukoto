//! What a running capture leaves behind (#145): the portal session, against
//! a fake ScreenCast portal on a private bus. ashpd only knows the session
//! bus of the environment, so each test runs again in a process of its own
//! that has the private bus there. No test reaches the user's portal.

mod support;

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};

use furikaerukoto_capture::portal::open_screencast;
use support::PrivateBus;
use zbus::message::Header;
use zbus::wire::{OwnedObjectPath, Variant};

const PORTAL: &str = "/org/freedesktop/portal/desktop";
type Options = HashMap<String, zbus::OwnedVariant>;

/// Set in the process of its own.
const OWN_PROCESS: &str = "FURIKAERUKOTO_TEST_OWN_PROCESS";

fn is_own_process() -> bool {
    std::env::var_os(OWN_PROCESS).is_some()
}

/// The test `name` alone, in a process of its own.
fn own_process(name: &str) -> Command {
    let mut test = Command::new(std::env::current_exe().unwrap());
    test.args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(OWN_PROCESS, "1");
    test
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

/// Runs `test`, the body of the test `name`, in a process of its own whose
/// session bus has a fake portal.
fn with_portal(name: &str, test: impl FnOnce(&FakePortal)) {
    if is_own_process() {
        return test(&FakePortal::serve());
    }
    let bus = PrivateBus::require();
    let mut own = own_process(name);
    own.env("DBUS_SESSION_BUS_ADDRESS", bus.address());
    expect_success(own.spawn().unwrap());
}

/// The sessions of the fake portal that are open, by path.
type Sessions = Arc<Mutex<Vec<String>>>;

/// Grants every screen cast at once.
struct FakePortal {
    sessions: Sessions,
    conn: zbus::Connection,
}

impl FakePortal {
    /// Fails if the bus has a portal already, so never replaces a real one.
    fn serve() -> Self {
        let sessions = Sessions::default();
        let cast = ScreenCastPortal(Arc::clone(&sessions));
        let conn = zbus::block_on(async {
            zbus::connection::Builder::session()
                .name("org.freedesktop.portal.Desktop")
                .serve_at(PORTAL, Registry)
                .serve_at(PORTAL, cast)
                .build()
                .await
                .unwrap()
        });
        Self { sessions, conn }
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

struct ScreenCastPortal(Sessions);

/// Answers the request of `options` with `results`.
async fn respond(
    conn: &zbus::Connection,
    header: &Header<'_>,
    options: &Options,
    results: HashMap<&str, Variant<'_>>,
) -> OwnedObjectPath {
    let path = handle(header, options, "request", "handle_token");
    let to = header.sender().unwrap().to_owned();
    let interface = "org.freedesktop.portal.Request";
    conn.emit_signal(Some(to), &path, interface, "Response", &(0u32, results))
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
        let session = Session(path.to_string(), Arc::clone(&self.0));
        conn.object_server().at(&path, session).await.unwrap();
        self.0.lock().unwrap().push(path.to_string());
        let results = HashMap::from([("session_handle", Variant::from(path.as_str()))]);
        respond(conn, &header, &options, results).await
    }

    async fn select_sources(
        &self,
        _session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> OwnedObjectPath {
        respond(conn, &header, &options, HashMap::new()).await
    }

    async fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> OwnedObjectPath {
        let streams = vec![(42u32, HashMap::<String, Variant<'_>>::new())];
        let results = HashMap::from([("streams", Variant::from(streams))]);
        respond(conn, &header, &options, results).await
    }

    fn open_pipe_wire_remote(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
    ) -> zbus::wire::OwnedFd {
        OwnedFd::from(std::fs::File::open("/dev/null").unwrap()).into()
    }
}

/// An open session: its path, and all of them.
struct Session(String, Sessions);

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl Session {
    fn close(&self) {
        self.1.lock().unwrap().retain(|path| *path != self.0);
    }
}

#[test]
fn a_dropped_screen_cast_closes_its_session() {
    with_portal("a_dropped_screen_cast_closes_its_session", |portal| {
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
    let name = "a_portal_that_hangs_or_is_gone_holds_nobody_up";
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
