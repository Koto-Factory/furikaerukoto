//! The app and its window process as `QObject`s (ADRs 0014, 0015):
//!
//! - `AppHost`, in the resident app: owns `fyi.yoroi.Furikaerukoto.App`,
//!   starts recording, carries out the tray's actions and supervises the
//!   window process ([`WindowSlot`]).
//! - `WindowLink`, in the window process: serves `Window1.Raise()` and asks
//!   the app to quit.
//!
//! The decisions live in [`crate::window_slot`] and the bus calls in
//! [`crate::app_bus`], both tested; this module only connects them to Qt.

// cxx-qt generates `unsafe` FFI glue, and cxx requires `unsafe extern
// "C++"` blocks. Allowed in this module only; there is no hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::pin::Pin;
use std::sync::OnceLock;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use furikaerukoto_core::log_line;

use crate::app_bus::{self, AppRequest, Claim, Start, StartGate, StartRequest};
use crate::launch::{self, Outcome};
use crate::mode::Mode;
use crate::program::current_program;
use crate::set_property::set;
use crate::window_slot::{Action, Request, WindowSlot};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, start_warning, READ, NOTIFY)]
        #[qproperty(QString, start_error, READ, NOTIFY)]
        type AppHost = super::AppHostRust;

        /// Takes the single-instance name and starts recording. `show_window`
        /// opens the window too; `tray` says whether the desktop shows the
        /// tray icon already. Without one the app waits for it (ADR 0018).
        #[qinvokable]
        fn start(self: Pin<&mut AppHost>, show_window: bool, tray: bool);

        /// Opens the window or brings it to the front.
        #[qinvokable]
        fn activate(self: Pin<&mut AppHost>);

        /// Left click on the tray icon.
        #[qinvokable]
        fn toggle(self: Pin<&mut AppHost>);

        /// Quits the app; recording stops with it.
        #[qinvokable]
        fn quit(self: Pin<&mut AppHost>);

        /// Stops recording (Pause).
        #[qinvokable]
        fn pause(self: Pin<&mut AppHost>);

        /// Starts recording again (Resume).
        #[qinvokable]
        fn resume(self: Pin<&mut AppHost>);

        /// The window process exited (called from C++).
        #[qinvokable]
        fn window_exited(self: Pin<&mut AppHost>);

        /// The app should quit now.
        #[qsignal]
        fn quit_requested(self: Pin<&mut AppHost>);
    }

    impl cxx_qt::Threading for AppHost {}

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type WindowLink = super::WindowLinkRust;

        /// In the window process started by the app: serve `Raise()`.
        /// Standalone windows (demo, screenshot) do nothing.
        #[qinvokable]
        fn connect(self: Pin<&mut WindowLink>);

        /// Quit furikaerukoto: asks the app; without one, closes the window.
        #[qinvokable]
        fn quit_app(self: Pin<&mut WindowLink>);

        /// The app asked to bring the window to the front.
        #[qsignal]
        fn raise_requested(self: Pin<&mut WindowLink>);

        /// No app runs: the window closes itself.
        #[qsignal]
        fn close_requested(self: Pin<&mut WindowLink>);
    }

    impl cxx_qt::Threading for WindowLink {}

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/app_support.h");
        /// `QT_QPA_PLATFORMTHEME=generic` before Qt starts (spike #81).
        fn use_generic_platform_theme();
        /// Ends what the former hides from Qt, once Qt has started.
        fn restore_current_desktop();
        /// Closing the last window (a popup) does not quit the app.
        fn keep_running_without_windows();
        /// The window process ends with its parent.
        fn die_with_parent(parent: i64);
        /// Starts `program --window` as a child of `host`.
        fn start_window(
            host: Pin<&mut AppHost>,
            program: &QString,
            theme: &QString,
            theme_set: bool,
        ) -> bool;
        /// SIGTERM to the window process.
        fn terminate_window(host: Pin<&mut AppHost>);
    }
}

/// The user's `QT_QPA_PLATFORMTHEME` before the app replaced it; the window
/// process gets it back.
static ORIGINAL_THEME: OnceLock<Option<String>> = OnceLock::new();

/// The app's connection, which owns `fyi.yoroi.Furikaerukoto.App`.
static APP_CONNECTION: OnceLock<zbus::Connection> = OnceLock::new();

/// Where `App1` calls go: to the `AppHost` once it exists, queued before.
#[derive(Default)]
struct Inbox {
    host: Option<cxx_qt::CxxQtThread<qobject::AppHost>>,
    queued: Vec<AppRequest>,
}

static INBOX: std::sync::Mutex<Inbox> = std::sync::Mutex::new(Inbox {
    host: None,
    queued: Vec::new(),
});

fn deliver(request: AppRequest) {
    let mut inbox = INBOX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match &inbox.host {
        Some(thread) => {
            let _ = thread.queue(move |host| host.request(request));
        }
        None if matches!(request, AppRequest::Start(_)) => {} // Drop replies "unavailable".
        None => inbox.queued.push(request),
    }
}

/// Single instance (ADR 0014), before Qt starts: takes the app's bus name,
/// or asks the running app to show its window if this launch wants one
/// (`show_window`). `false`: another app runs and this process should exit.
///
/// # Errors
/// A message if the session bus cannot be used.
pub fn claim_app_name(show_window: bool) -> Result<bool, String> {
    let claimed = zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let claim = app_bus::claim_app(&conn, show_window, deliver).await?;
        Ok::<_, zbus::Error>((conn, claim))
    });
    match claimed {
        Ok((conn, Claim::Owned)) => {
            let _ = APP_CONNECTION.set(conn);
            Ok(true)
        }
        Ok((_, Claim::AlreadyRunning)) => Ok(false),
        Err(e) => Err(format!("cannot take the app's bus name: {e}")),
    }
}

/// Called by `main` in the app process before Qt starts.
pub fn prepare_app_process() {
    let _ = ORIGINAL_THEME.set(std::env::var("QT_QPA_PLATFORMTHEME").ok());
    qobject::use_generic_platform_theme();
    qobject::keep_running_without_windows();
}

/// Called by `main` once the `QGuiApplication` exists.
pub fn qt_started() {
    qobject::restore_current_desktop();
}

/// Called by `main` in a window process the app started.
pub fn prepare_window_process() {
    if let Some(parent) = std::env::var("FURIKAERUKOTO_APP_PID")
        .ok()
        .and_then(|p| p.parse::<i64>().ok())
    {
        qobject::die_with_parent(parent);
    }
}

/// Backing data of [`qobject::AppHost`].
pub struct AppHostRust {
    slot: WindowSlot,
    starts: StartGate,
    /// Keeps the bus name; set once it is owned.
    conn: Option<zbus::Connection>,
    /// While a daemon the app started itself runs (ADR 0016): why systemd
    /// could not start it. Empty otherwise.
    start_warning: QString,
    /// Why the last start failed altogether; empty after a start worked.
    start_error: QString,
    /// Process id of the daemon the app started, while it runs.
    own_daemon: Option<u32>,
}

impl Default for AppHostRust {
    fn default() -> Self {
        Self {
            slot: WindowSlot::new(true),
            starts: StartGate::default(),
            conn: None,
            start_warning: QString::default(),
            start_error: QString::default(),
            own_daemon: None,
        }
    }
}

impl qobject::AppHost {
    fn start(mut self: Pin<&mut Self>, show_window: bool, tray: bool) {
        self.as_mut().rust_mut().slot = WindowSlot::new(tray);
        let Some(conn) = APP_CONNECTION.get().cloned() else {
            // `main` claims the name before Qt starts; nothing else gets here.
            log_line!("furikaerukoto-ui: the app started without its bus name");
            return;
        };
        self.as_mut().rust_mut().conn = Some(conn.clone());

        // Requests that came in before this object existed, then the rest.
        let thread = self.qt_thread();
        let queued = {
            let mut inbox = INBOX
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inbox.host = Some(thread);
            std::mem::take(&mut inbox.queued)
        };
        if show_window {
            self.as_mut().request(AppRequest::Activate);
        }
        for request in queued {
            self.as_mut().request(request);
        }

        if !tray {
            self.as_mut().wait_for_tray(conn);
        }

        // Launches the daemon if it is not running (ADRs 0014, 0016).
        self.start_daemon(None);
    }

    /// Tells the slot once the desktop has a tray (ADR 0018).
    fn wait_for_tray(self: Pin<&mut Self>, conn: zbus::Connection) {
        log_line!("furikaerukoto-ui: no tray yet; waiting for one");
        let thread = self.qt_thread();
        std::thread::spawn(
            move || match zbus::block_on(app_bus::wait_for_tray(&conn)) {
                Ok(()) => {
                    log_line!("furikaerukoto-ui: the tray is there");
                    let _ = thread.queue(|mut host| host.as_mut().rust_mut().slot.tray_appeared());
                }
                Err(e) => log_line!("furikaerukoto-ui: cannot wait for the tray: {e}"),
            },
        );
    }

    /// Calls `Start()`; if systemd cannot start the daemon, runs it here
    /// (ADR 0016). The outcome goes to `startWarning` / `startError`.
    fn start_daemon(mut self: Pin<&mut Self>, request: Option<StartRequest>) {
        let Some(conn) = self.rust().conn.clone() else {
            return;
        };
        let quitting = self.rust().slot.quitting();
        let queued = request.as_ref().map_or_default(|r| r.received.elapsed());
        if let Err(reason) = self.as_mut().rust_mut().starts.begin(quitting, queued) {
            if let Some(request) = request {
                request.finish(Err(reason));
            }
            return;
        }
        let action = request.as_ref().map_or(Start::Resume, |r| r.action);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let outcome = action.run(&conn, launch::start);
            let result = outcome.result();
            let _ = thread.queue(move |mut host| {
                host.as_mut().rust_mut().starts.finished();
                host.started(outcome);
                if let Some(request) = request {
                    request.finish(result);
                }
            });
        });
    }

    /// Takes over what [`Self::start_daemon`] found, on the Qt thread.
    fn started(mut self: Pin<&mut Self>, outcome: Outcome) {
        match outcome {
            Outcome::Started => {
                set!(self, start_error, start_error_changed, QString::default());
            }
            Outcome::Unsupervised { reason, child } => {
                log_line!(
                    "furikaerukoto-ui: started the daemon without systemd (pid {}): {reason}",
                    child.0.id()
                );
                let pid = child.0.id();
                self.as_mut().rust_mut().own_daemon = Some(pid);
                set!(self, start_error, start_error_changed, QString::default());
                set!(
                    self,
                    start_warning,
                    start_warning_changed,
                    QString::from(format!("Running without systemd: {reason}").as_str())
                );
                // Reaps the child; the warning goes with it.
                let thread = self.qt_thread();
                let mut child = child.0;
                std::thread::spawn(move || {
                    let status = child.wait();
                    log_line!("furikaerukoto-ui: the daemon it started ended: {status:?}");
                    let _ = thread.queue(move |host| host.own_daemon_ended(pid));
                });
            }
            Outcome::Failed(reason) => {
                log_line!("furikaerukoto-ui: cannot start recording: {reason}");
                set!(
                    self,
                    start_error,
                    start_error_changed,
                    QString::from(format!("Cannot start: {reason}").as_str())
                );
            }
        }
    }

    /// The daemon the app started (`pid`) exited.
    fn own_daemon_ended(mut self: Pin<&mut Self>, pid: u32) {
        if self.rust().own_daemon != Some(pid) {
            return;
        }
        self.as_mut().rust_mut().own_daemon = None;
        set!(
            self,
            start_warning,
            start_warning_changed,
            QString::default()
        );
    }

    fn request(self: Pin<&mut Self>, request: AppRequest) {
        match request {
            AppRequest::Activate => self.handle(Request::Activate),
            AppRequest::Quit => self.handle(Request::Quit),
            AppRequest::Start(request) => self.start_daemon(Some(request)),
        }
    }

    fn activate(self: Pin<&mut Self>) {
        self.handle(Request::Activate);
    }

    fn toggle(self: Pin<&mut Self>) {
        self.handle(Request::Toggle);
    }

    fn quit(self: Pin<&mut Self>) {
        self.handle(Request::Quit);
    }

    fn window_exited(self: Pin<&mut Self>) {
        self.handle(Request::WindowExited);
    }

    fn pause(self: Pin<&mut Self>) {
        self.daemon_call("pause", |conn| async move {
            app_bus::stop_recording(&conn).await
        });
    }

    fn resume(self: Pin<&mut Self>) {
        self.start_daemon(None);
    }

    /// Runs a daemon call on its own thread; a failure is logged (the tray
    /// shows the state the daemon reports).
    fn daemon_call<F, Fut>(self: Pin<&mut Self>, what: &'static str, call: F)
    where
        F: FnOnce(zbus::Connection) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = zbus::Result<()>>,
    {
        let Some(conn) = self.rust().conn.clone() else {
            return;
        };
        std::thread::spawn(move || {
            if let Err(e) = zbus::block_on(call(conn)) {
                log_line!("furikaerukoto-ui: cannot {what} recording: {e}");
            }
        });
    }

    fn handle(mut self: Pin<&mut Self>, request: Request) {
        let action = self.as_mut().rust_mut().slot.handle(request);
        match action {
            Action::Spawn => {
                let program = current_program().map_or_else(
                    |_| "furikaerukoto-ui".to_owned(),
                    |p| p.to_string_lossy().into_owned(),
                );
                let theme = ORIGINAL_THEME.get().cloned().flatten();
                let started = qobject::start_window(
                    self.as_mut(),
                    &QString::from(program.as_str()),
                    &QString::from(theme.as_deref().unwrap_or("")),
                    theme.is_some(),
                );
                if !started {
                    log_line!("furikaerukoto-ui: a window process is still running");
                }
            }
            Action::Raise => {
                if let Some(conn) = self.rust().conn.clone() {
                    std::thread::spawn(move || {
                        if let Err(e) = zbus::block_on(app_bus::raise_window(&conn)) {
                            log_line!("furikaerukoto-ui: cannot raise the window: {e}");
                        }
                    });
                }
            }
            Action::Terminate | Action::TerminateThenQuit => qobject::terminate_window(self),
            Action::Quit => self.quit_requested(),
            Action::Nothing => {}
        }
    }
}

/// Backing data of [`qobject::WindowLink`].
#[derive(Default)]
pub struct WindowLinkRust {
    conn: Option<zbus::Connection>,
}

impl qobject::WindowLink {
    fn connect(self: Pin<&mut Self>) {
        // Only the window the app started: demos and screenshots stand alone.
        if !Mode::current().window {
            return;
        }
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = zbus::block_on(async {
                let conn = zbus::Connection::session().await?;
                let raises = thread.clone();
                app_bus::serve_window(&conn, move || {
                    let _ = raises.queue(qobject::WindowLink::raise_requested);
                })
                .await?;
                Ok::<_, zbus::Error>(conn)
            });
            match result {
                Ok(conn) => {
                    let _ =
                        thread.queue(move |mut link| link.as_mut().rust_mut().conn = Some(conn));
                }
                Err(e) => log_line!("furikaerukoto-ui: window: cannot serve Raise: {e}"),
            }
        });
    }

    fn quit_app(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        let conn = self.rust().conn.clone();
        std::thread::spawn(move || {
            let asked = zbus::block_on(async {
                let conn = match conn {
                    Some(conn) => conn,
                    None => zbus::Connection::session().await?,
                };
                app_bus::quit_app(&conn).await
            });
            // The app ends this process; without one, close ourselves.
            if !matches!(asked, Ok(true)) {
                let _ = thread.queue(qobject::WindowLink::close_requested);
            }
        });
    }
}
