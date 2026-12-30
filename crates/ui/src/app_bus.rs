//! The app's and the window's own bus names (ADRs 0014 and 0015), and the
//! daemon calls the tray makes. Private interfaces, not public API
//! (`docs/architecture.md`).
//!
//! - The app owns [`APP_BUS_NAME`] (single instance) and serves
//!   `fyi.yoroi.Furikaerukoto.App1` with `Activate`, `Quit`, `Resume` and `Restart`. Owning
//!   the name is also what the daemon follows to stop with the app.
//! - The window process owns [`WINDOW_BUS_NAME`] and serves
//!   `fyi.yoroi.Furikaerukoto.Window1.Raise()`.

use std::future::poll_fn;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use crate::launch::Outcome;
use crate::read_timer::within;

use zbus::export::futures_core::Stream;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::proxy::MethodFlags;
use zbus::{Connection, interface};

use crate::dbus::{BUS_NAME, INTERFACE, OBJECT_PATH, is_not_running};

/// Owned by the app while it runs.
pub const APP_BUS_NAME: &str = "fyi.yoroi.Furikaerukoto.App";
/// Object path of `App1`.
pub const APP_PATH: &str = "/fyi/yoroi/Furikaerukoto/App";
/// The app's private interface.
pub const APP_INTERFACE: &str = "fyi.yoroi.Furikaerukoto.App1";
/// Owned by the window process while it runs.
pub const WINDOW_BUS_NAME: &str = "fyi.yoroi.Furikaerukoto.Window";
/// Object path of `Window1`.
pub const WINDOW_PATH: &str = "/fyi/yoroi/Furikaerukoto/Window";
/// Owned by whatever collects tray icons (`StatusNotifierItem`).
pub const TRAY_WATCHER: &str = "org.kde.StatusNotifierWatcher";
/// The window's private interface.
pub const WINDOW_INTERFACE: &str = "fyi.yoroi.Furikaerukoto.Window1";

const DISPATCH: Duration = Duration::from_secs(5);

/// The two private app calls (ADR 0034). Only Restart clears the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Resume,
    Restart,
}

impl Start {
    fn method(self) -> &'static str {
        match self {
            Self::Resume => "Resume",
            Self::Restart => "Restart",
        }
    }

    /// On the app worker, even if the requesting window has already closed.
    pub fn run(self, conn: &Connection, start: impl FnOnce(&Connection) -> Outcome) -> Outcome {
        if self == Self::Restart
            && let Err(e) = zbus::block_on(stop_recording(conn))
        {
            return Outcome::Failed(format!("cannot stop recording: {e}"));
        }
        start(conn)
    }
}

/// Owned by the app host. Check before dispatching any worker, even at launch.
#[derive(Default)]
pub struct StartGate {
    busy: bool,
}

impl StartGate {
    pub fn begin(&mut self, quitting: bool, queued: Duration) -> Result<(), String> {
        if quitting || queued >= DISPATCH {
            return Err("app unavailable".into());
        }
        if self.busy {
            return Err("another start is in progress".into());
        }
        self.busy = true;
        Ok(())
    }

    pub fn finished(&mut self) {
        self.busy = false;
    }
}

#[derive(Default)]
struct Reply {
    result: Option<Result<(), String>>,
    waiting: Option<Waker>,
}

/// The app gets the only writer. As in the daemon's save worker, wake the
/// method future when done, without blocking the D-Bus dispatcher.
pub struct StartRequest {
    pub action: Start,
    pub received: Instant,
    reply: Arc<Mutex<Reply>>,
}

impl StartRequest {
    pub fn finish(self, result: Result<(), String>) {
        self.reply
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .result = Some(result);
    }
}

impl Drop for StartRequest {
    fn drop(&mut self) {
        let mut reply = self
            .reply
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reply
            .result
            .get_or_insert_with(|| Err("app unavailable".into()));
        let waiting = reply.waiting.take();
        drop(reply);
        if let Some(waker) = waiting {
            waker.wake();
        }
    }
}

/// A request another process sent the app.
pub enum AppRequest {
    /// Show the window (a second launch, the menu entry).
    Activate,
    /// Quit the app (from the window).
    Quit,
    Start(StartRequest),
}

/// Whether this process became the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// It owns [`APP_BUS_NAME`] now.
    Owned,
    /// Another app runs; it was asked to show its window, if wanted.
    AlreadyRunning,
}

type Callback<T> = Box<dyn Fn(T) + Send + Sync>;

struct AppService {
    on_request: Callback<AppRequest>,
}

impl AppService {
    async fn start(&self, action: Start) -> zbus::fdo::Result<()> {
        let reply = Arc::new(Mutex::new(Reply::default()));
        (self.on_request)(AppRequest::Start(StartRequest {
            action,
            received: Instant::now(),
            reply: reply.clone(),
        }));
        poll_fn(|cx| {
            let mut slot = reply
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(result) = slot.result.take() {
                return Poll::Ready(result.map_err(zbus::fdo::Error::Failed));
            }
            slot.waiting = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

#[interface(name = "fyi.yoroi.Furikaerukoto.App1")]
impl AppService {
    async fn resume(&self) -> zbus::fdo::Result<()> {
        self.start(Start::Resume).await
    }

    async fn restart(&self) -> zbus::fdo::Result<()> {
        self.start(Start::Restart).await
    }

    /// Shows the window, or brings it to the front.
    fn activate(&self) {
        (self.on_request)(AppRequest::Activate);
    }

    /// Quits the app; recording stops with it.
    fn quit(&self) {
        (self.on_request)(AppRequest::Quit);
    }
}

struct WindowService {
    on_raise: Callback<()>,
}

#[interface(name = "fyi.yoroi.Furikaerukoto.Window1")]
impl WindowService {
    /// Brings the window to the front.
    fn raise(&self) {
        (self.on_raise)(());
    }
}

/// Serves `App1` on `conn` and takes [`APP_BUS_NAME`]. If another process
/// owns it, returns [`Claim::AlreadyRunning`], after asking that one to
/// `Activate` if this launch wants a window (`show_window`; a background
/// start does not, ADR 0018). `on_request` runs on zbus's thread.
///
/// # Errors
/// Bus errors.
pub async fn claim_app(
    conn: &Connection,
    show_window: bool,
    on_request: impl Fn(AppRequest) + Send + Sync + 'static,
) -> zbus::Result<Claim> {
    let service = AppService {
        on_request: Box::new(on_request),
    };
    conn.object_server().at(APP_PATH, service).await?;
    // zbus reports a taken name as `NameTaken`, not as the `Exists` reply.
    let taken = match conn
        .request_name_with_flags(APP_BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => false,
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            true
        }
        Err(e) => return Err(e),
    };
    if !taken {
        return Ok(Claim::Owned);
    }
    conn.object_server()
        .remove::<AppService, _>(APP_PATH)
        .await?;
    if !show_window {
        return Ok(Claim::AlreadyRunning);
    }
    call(
        conn,
        APP_BUS_NAME,
        APP_PATH,
        APP_INTERFACE,
        "Activate",
        MethodFlags::NO_AUTO_START,
    )
    .await?;
    Ok(Claim::AlreadyRunning)
}

/// Waits until the desktop has a tray: [`TRAY_WATCHER`] has an owner. At
/// login the app can be up first (ADR 0018). Event-driven, no polling.
///
/// # Errors
/// Bus errors, or the connection closed.
pub async fn wait_for_tray(conn: &Connection) -> zbus::Result<()> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    // Subscribed before asking, so an owner in between is not missed.
    let mut changes = dbus
        .receive_name_owner_changed_with_args(&[(0, TRAY_WATCHER)])
        .await?;
    if dbus.name_has_owner(TRAY_WATCHER.try_into()?).await? {
        return Ok(());
    }
    while let Some(change) = poll_fn(|cx| Pin::new(&mut changes).poll_next(cx)).await {
        if change.args()?.new_owner().is_some() {
            return Ok(());
        }
    }
    Err(zbus::Error::Failure("the bus connection closed".into()))
}

/// Calls `method` without arguments and without a reply value.
async fn call(
    conn: &Connection,
    destination: &'static str,
    path: &'static str,
    interface: &'static str,
    method: &str,
    flags: MethodFlags,
) -> zbus::Result<()> {
    let seconds = match method {
        "Start" => 25,
        "Resume" => 40,
        "Restart" => 45,
        _ => 5,
    };
    within(method, Duration::from_secs(seconds), async {
        let proxy: zbus::Proxy<'_> = zbus::proxy::Builder::new(conn)
            .destination(destination)
            .path(path)
            .interface(interface)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        proxy
            .call_with_flags::<_, _, ()>(method, flags, &())
            .await
            .map(|_| ())
    })
    .await
}

/// The only start path for the two window pages.
pub async fn start_from_window(action: Start) -> Result<(), String> {
    let conn = within("session bus", DISPATCH, Connection::session())
        .await
        .map_err(|e| e.to_string())?;
    ask_to_start(&conn, action).await
}

async fn ask_to_start(conn: &Connection, action: Start) -> Result<(), String> {
    call(
        conn,
        APP_BUS_NAME,
        APP_PATH,
        APP_INTERFACE,
        action.method(),
        MethodFlags::NO_AUTO_START,
    )
    .await
    .map_err(|e| match &e {
        _ if is_not_running(&e) => "launch furikaerukoto first".to_owned(),
        zbus::Error::FDO(error)
            if matches!(
                **error,
                zbus::fdo::Error::UnknownMethod(_)
                    | zbus::fdo::Error::UnknownInterface(_)
                    | zbus::fdo::Error::UnknownObject(_)
            ) =>
        {
            "quit and reopen furikaerukoto to use the updated app".to_owned()
        }
        zbus::Error::FDO(error) => {
            if let zbus::fdo::Error::Failed(reason) = error.as_ref() {
                reason.clone()
            } else {
                e.to_string()
            }
        }
        _ => crate::dbus::describe(&e),
    })
}

/// Asks the running app to quit, without starting anything. `false` if no
/// app runs.
///
/// # Errors
/// Bus errors other than "nobody owns the name".
pub async fn quit_app(conn: &Connection) -> zbus::Result<bool> {
    match call(
        conn,
        APP_BUS_NAME,
        APP_PATH,
        APP_INTERFACE,
        "Quit",
        MethodFlags::NO_AUTO_START,
    )
    .await
    {
        Ok(()) => Ok(true),
        Err(e) if is_not_running(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Serves `Window1` on `conn` and takes [`WINDOW_BUS_NAME`].
///
/// # Errors
/// Bus errors, or the name is taken (another window runs).
pub async fn serve_window(
    conn: &Connection,
    on_raise: impl Fn() + Send + Sync + 'static,
) -> zbus::Result<()> {
    let service = WindowService {
        on_raise: Box::new(move |()| on_raise()),
    };
    conn.object_server().at(WINDOW_PATH, service).await?;
    match conn
        .request_name_with_flags(WINDOW_BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await?
    {
        RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => Ok(()),
        RequestNameReply::Exists | RequestNameReply::InQueue => Err(zbus::Error::NameTaken),
    }
}

/// Asks the window process to come to the front.
///
/// # Errors
/// Bus errors, also when no window runs.
pub async fn raise_window(conn: &Connection) -> zbus::Result<()> {
    call(
        conn,
        WINDOW_BUS_NAME,
        WINDOW_PATH,
        WINDOW_INTERFACE,
        "Raise",
        MethodFlags::NO_AUTO_START,
    )
    .await
}

/// Calls the daemon's `Start` (ADR 0014). May start the daemon through
/// D-Bus activation, which is how the app launches it.
///
/// # Errors
/// Bus errors, also when activation fails.
pub async fn start_recording(conn: &Connection) -> zbus::Result<()> {
    call(
        conn,
        BUS_NAME,
        OBJECT_PATH,
        INTERFACE,
        "Start",
        MethodFlags::empty(),
    )
    .await
}

/// Calls the daemon's `Stop` with `NO_AUTO_START`: pausing never starts the
/// daemon. No daemon means nothing records: `Ok`.
///
/// # Errors
/// Other bus errors.
pub async fn stop_recording(conn: &Connection) -> zbus::Result<()> {
    match call(
        conn,
        BUS_NAME,
        OBJECT_PATH,
        INTERFACE,
        "Stop",
        MethodFlags::NO_AUTO_START,
    )
    .await
    {
        Err(e) if is_not_running(&e) => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::test_bus::PrivateBus;
    use crate::test_daemon::{FakeRecorder, TestDaemon};
    use zbus::names::BusName;

    const WAIT: Duration = Duration::from_secs(5);

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        zbus::block_on(f)
    }

    #[test]
    fn the_first_app_owns_the_name_and_a_second_one_activates_it() {
        let bus = PrivateBus::start();
        let first = bus.connect();
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let claim = block(claim_app(&first, true, move |r| {
            let _ = tx.lock().unwrap().send(r);
        }));
        assert_eq!(claim.unwrap(), Claim::Owned);

        let second = bus.connect();
        let claim = block(claim_app(&second, true, |_| {
            panic!("the second app got a request")
        }));
        assert_eq!(claim.unwrap(), Claim::AlreadyRunning);
        assert!(matches!(rx.recv_timeout(WAIT), Ok(AppRequest::Activate)));

        // The first one still owns the name.
        let dbus = block(zbus::fdo::DBusProxy::new(&second)).unwrap();
        let owner = block(dbus.get_name_owner(BusName::try_from(APP_BUS_NAME).unwrap())).unwrap();
        assert_eq!(owner.as_str(), first.unique_name().unwrap().as_str());
    }

    /// Autostart while the app runs must not open its window (ADR 0018).
    #[test]
    fn a_second_background_start_leaves_the_running_app_alone() {
        let bus = PrivateBus::start();
        let first = bus.connect();
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        block(claim_app(&first, true, move |r| {
            let _ = tx.lock().unwrap().send(r);
        }))
        .unwrap();
        let second = bus.connect();
        let claim = block(claim_app(&second, false, |_| {}));
        assert_eq!(claim.unwrap(), Claim::AlreadyRunning);
        // A request sent afterwards is the first one to arrive.
        block(quit_app(&second)).unwrap();
        assert!(matches!(rx.recv_timeout(WAIT), Ok(AppRequest::Quit)));
    }

    /// Runs [`wait_for_tray`] on its own thread; receives its end.
    fn waiting(bus: &PrivateBus) -> mpsc::Receiver<bool> {
        let conn = bus.connect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(block(wait_for_tray(&conn)).is_ok());
        });
        rx
    }

    #[test]
    fn a_late_tray_is_noticed() {
        let bus = PrivateBus::start();
        let rx = waiting(&bus);
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(300)),
            Err(mpsc::RecvTimeoutError::Timeout),
            "there is no tray yet"
        );
        let tray = bus.connect();
        block(tray.request_name(TRAY_WATCHER)).unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(true));
    }

    #[test]
    fn a_tray_that_is_already_there_is_noticed() {
        let bus = PrivateBus::start();
        let tray = bus.connect();
        block(tray.request_name(TRAY_WATCHER)).unwrap();
        assert_eq!(waiting(&bus).recv_timeout(WAIT), Ok(true));
    }

    #[test]
    fn both_window_actions_reach_the_app_on_a_bus_with_broken_activation() {
        use crate::launch::{self, Outcome};
        for action in [Start::Resume, Start::Restart] {
            let bus = PrivateBus::start();
            let app = bus.connect();
            let (tx, rx) = mpsc::channel();
            block(claim_app(&app, false, move |request| {
                tx.send(request).unwrap();
            }))
            .unwrap();
            let window = bus.connect();
            let (done, reply) = mpsc::channel();
            std::thread::spawn(move || {
                let result = block(ask_to_start(&window, action));
                drop(window);
                done.send(result).unwrap();
            });
            let AppRequest::Start(request) = rx.recv_timeout(WAIT).unwrap() else {
                panic!()
            };
            assert_eq!(request.action, action);
            assert!(!bus.activated().exists());
            assert!(reply.try_recv().is_err());
            let mut daemon = None;
            let outcome = action.run(&app, |conn| {
                launch::start_with(
                    conn,
                    || {
                        assert!(bus.activated().exists());
                        daemon = Some(TestDaemon::serve(&bus, FakeRecorder::default()));
                        std::process::Command::new("sleep").arg("30").spawn()
                    },
                    WAIT,
                )
            });
            request.finish(outcome.result());
            let Outcome::Unsupervised { reason, mut child } = outcome else {
                panic!("{outcome:?}")
            };
            reply.recv_timeout(WAIT).unwrap().unwrap();
            assert!(reason.contains("exited"));
            assert!(child.0.try_wait().unwrap().is_none());
            assert_eq!(daemon.unwrap().recorder.starts.load(Ordering::SeqCst), 0);
            let _ = child.0.kill();
            child.0.wait().unwrap();
        }
    }

    #[test]
    fn if_the_daemon_disappears_after_stop_the_app_still_attempts_fallback() {
        let bus = PrivateBus::start();
        let daemon = TestDaemon::serve(&bus, FakeRecorder::recording(1.0, 100));
        let outcome = Start::Restart.run(&bus.connect(), |conn| {
            assert_eq!(daemon.recorder.stops.load(Ordering::SeqCst), 1);
            daemon.close();
            crate::launch::start_with(conn, || Err(std::io::Error::other("missing sibling")), WAIT)
        });
        assert!(bus.activated().exists());
        assert!(outcome.result().unwrap_err().contains("missing sibling"));
    }

    #[test]
    fn restart_alone_stops_first_and_a_failed_stop_aborts() {
        let bus = PrivateBus::start();
        let daemon = TestDaemon::serve(&bus, FakeRecorder::default());
        let client = bus.connect();
        for action in [Start::Resume, Start::Restart] {
            let outcome = action.run(&client, |conn| {
                assert_eq!(
                    daemon.recorder.stops.load(Ordering::SeqCst),
                    usize::from(action == Start::Restart)
                );
                crate::launch::start(conn)
            });
            outcome.result().unwrap();
        }
        assert_eq!(daemon.recorder.starts.load(Ordering::SeqCst), 2);
        daemon.close();
        let wrong = bus.connect();
        block(wrong.request_name(BUS_NAME)).unwrap();
        // An object server without the daemon interface returns UnknownObject.
        let _ = wrong.object_server();
        assert!(
            Start::Restart
                .run(&client, |_| panic!("started after failed Stop"))
                .result()
                .is_err()
        );
    }

    #[test]
    fn only_a_fresh_request_can_start_and_only_one_at_a_time() {
        let mut gate = StartGate::default();
        assert!(gate.begin(false, Duration::from_secs(6)).is_err());
        assert!(gate.begin(true, Duration::ZERO).is_err());
        gate.begin(false, Duration::ZERO).unwrap();
        assert!(gate.begin(false, Duration::ZERO).is_err());
        gate.finished();
        gate.begin(false, Duration::ZERO).unwrap();
    }

    #[test]
    fn no_app_cannot_start_or_stop_anything() {
        let bus = PrivateBus::start();
        let client = bus.connect();
        for action in [Start::Resume, Start::Restart] {
            let error = block(ask_to_start(&client, action)).unwrap_err();
            assert!(error.contains("launch furikaerukoto"), "{error}");
        }
        assert!(!bus.activated().exists());
        let old = bus.connect();
        block(old.object_server().at(
            APP_PATH,
            WindowService {
                on_raise: Box::new(|()| {}),
            },
        ))
        .unwrap();
        block(old.request_name(APP_BUS_NAME)).unwrap();
        let error = block(ask_to_start(&client, Start::Restart)).unwrap_err();
        assert!(error.contains("reopen"), "{error}");
        assert!(!bus.activated().exists());
    }

    #[test]
    fn a_dropped_or_failed_request_replies_with_the_reason() {
        let bus = PrivateBus::start();
        let app = bus.connect();
        block(claim_app(&app, false, |r| {
            if let AppRequest::Start(request) = r
                && request.action == Start::Restart
            {
                request.finish(Err("child exited".to_owned()));
            }
        }))
        .unwrap();
        let window = bus.connect();
        assert!(
            block(ask_to_start(&window, Start::Resume))
                .unwrap_err()
                .contains("unavailable")
        );
        assert_eq!(
            block(ask_to_start(&window, Start::Restart)),
            Err("child exited".to_owned())
        );
    }

    #[test]
    fn quit_reaches_the_app() {
        let bus = PrivateBus::start();
        let app = bus.connect();
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        block(claim_app(&app, true, move |r| {
            let _ = tx.lock().unwrap().send(r);
        }))
        .unwrap();
        let window = bus.connect();
        assert!(block(quit_app(&window)).unwrap());
        assert!(matches!(rx.recv_timeout(WAIT), Ok(AppRequest::Quit)));
    }

    #[test]
    fn quit_without_an_app_reports_false() {
        let bus = PrivateBus::start();
        assert!(!block(quit_app(&bus.connect())).unwrap());
    }

    #[test]
    fn raise_reaches_the_window() {
        let bus = PrivateBus::start();
        let window = bus.connect();
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        block(serve_window(&window, move || {
            let _ = tx.lock().unwrap().send(());
        }))
        .unwrap();
        block(raise_window(&bus.connect())).unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(()));
    }

    #[test]
    fn a_second_window_cannot_take_the_name() {
        let bus = PrivateBus::start();
        let first = bus.connect();
        block(serve_window(&first, || {})).unwrap();
        assert!(block(serve_window(&bus.connect(), || {})).is_err());
    }

    /// The app launches the daemon by calling `Start` (ADR 0014); the test
    /// bus "activates" it by touching a file.
    #[test]
    fn start_recording_activates_the_daemon() {
        let bus = PrivateBus::start();
        // The fake activation exits 1, so the call fails; it was made.
        let _ = block(start_recording(&bus.connect()));
        assert!(
            bus.activated().exists(),
            "Start did not activate the daemon"
        );
    }

    #[test]
    fn stop_recording_never_activates_and_succeeds_without_a_daemon() {
        let bus = PrivateBus::start();
        block(stop_recording(&bus.connect())).unwrap();
        assert!(!bus.activated().exists(), "Stop activated the daemon");
    }

    #[test]
    fn start_and_stop_reach_a_running_daemon() {
        let bus = PrivateBus::start();
        let daemon = TestDaemon::serve(&bus, FakeRecorder::default());
        let calls = || {
            let count = |n: &AtomicUsize| n.load(Ordering::SeqCst);
            (
                count(&daemon.recorder.starts),
                count(&daemon.recorder.stops),
            )
        };
        let client = bus.connect();
        block(start_recording(&client)).unwrap();
        assert_eq!(calls(), (1, 0));
        block(stop_recording(&client)).unwrap();
        assert_eq!(calls(), (1, 1));
    }

    /// The daemon stops with the owner of this name (ADR 0014).
    #[test]
    fn the_daemon_follows_the_name_the_app_owns() {
        assert_eq!(APP_BUS_NAME, furikaerukoto_daemon::APP_BUS_NAME);
    }
}
