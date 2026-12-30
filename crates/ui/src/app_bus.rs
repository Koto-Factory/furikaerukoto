//! The app's and the window's own bus names (ADRs 0014 and 0015), and the
//! daemon calls the tray makes. Private interfaces, not public API
//! (`docs/architecture.md`).
//!
//! - The app owns [`APP_BUS_NAME`] (single instance) and serves
//!   `fyi.yoroi.Furikaerukoto.App1` with `Activate()` and `Quit()`. Owning
//!   the name is also what the daemon follows to stop with the app.
//! - The window process owns [`WINDOW_BUS_NAME`] and serves
//!   `fyi.yoroi.Furikaerukoto.Window1.Raise()`.

use std::future::poll_fn;
use std::pin::Pin;

use zbus::export::futures_core::Stream;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::proxy::MethodFlags;
use zbus::{Connection, interface};

use crate::dbus::{BUS_NAME, INTERFACE, OBJECT_PATH};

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

/// A request another process sent the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRequest {
    /// Show the window (a second launch, the menu entry).
    Activate,
    /// Quit the app (from the window).
    Quit,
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

#[interface(name = "fyi.yoroi.Furikaerukoto.App1")]
impl AppService {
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
}

/// The name has no owner and nothing was (or could be) started for it.
fn is_not_running(e: &zbus::Error) -> bool {
    match e {
        zbus::Error::MethodError(name, _, _) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        ),
        zbus::Error::FDO(e) => matches!(
            **e,
            zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
        ),
        _ => false,
    }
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
        assert_eq!(rx.recv_timeout(WAIT), Ok(AppRequest::Activate));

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
        assert_eq!(rx.recv_timeout(WAIT), Ok(AppRequest::Quit));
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
        for method in ["Resume", "Restart"] {
            let bus = PrivateBus::start();
            let app = bus.connect();
            let (tx, rx) = mpsc::channel();
            block(claim_app(&app, false, move |request| {
                tx.send(request).unwrap()
            }))
            .unwrap();
            let window = bus.connect();
            let (done, reply) = mpsc::channel();
            std::thread::spawn(move || {
                let result = block(call(
                    &window,
                    APP_BUS_NAME,
                    APP_PATH,
                    APP_INTERFACE,
                    method,
                    MethodFlags::NO_AUTO_START,
                ));
                done.send(result).unwrap();
            });
            let request = rx.recv_timeout(WAIT).unwrap_or_else(|_| {
                panic!("{method} did not reach the app: {:?}", reply.try_recv())
            });
            assert!(!bus.activated().exists());
            drop(request);
        }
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
        assert_eq!(rx.recv_timeout(WAIT), Ok(AppRequest::Quit));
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
