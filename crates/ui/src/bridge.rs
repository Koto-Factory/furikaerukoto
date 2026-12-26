//! The `QObject` the QML binds to: `DaemonStatus` in the QML module
//! `fyi.yoroi.Furikaerukoto`. It owns the view model; a background thread
//! follows the daemon over D-Bus and queues every change onto the Qt thread.

// cxx-qt generates `unsafe` FFI glue for the bridge, and cxx requires
// `unsafe extern "C++"` blocks to declare C++ types. The workspace denies
// `unsafe_code`; it is allowed in this module only, because the bridge cannot
// be written without it (cxx-qt rejects attributes on the bridge itself).
// There is no hand-written unsafe code here.
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QUrl};

use crate::model::{Event, UiState, view};
use crate::watch;
use furikaerukoto_core::locations::config_path;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, state_kind, READ, NOTIFY)]
        #[qproperty(QString, state_text, READ, NOTIFY)]
        #[qproperty(QString, buffered_time, READ, NOTIFY)]
        #[qproperty(QString, buffered_size, READ, NOTIFY)]
        #[qproperty(QString, error_text, READ, NOTIFY)]
        #[qproperty(QString, wake_phrase, READ, NOTIFY)]
        #[qproperty(QString, wake_phrase_model, READ, NOTIFY)]
        #[qproperty(bool, saving, READ, NOTIFY)]
        #[qproperty(QString, last_clip, READ, NOTIFY)]
        #[qproperty(QString, last_failure, READ, NOTIFY)]
        #[qproperty(QString, tray_text, READ, NOTIFY)]
        #[qproperty(bool, active, READ, NOTIFY)]
        #[qproperty(bool, can_save, READ, NOTIFY)]
        #[qproperty(QString, config_path, READ, NOTIFY)]
        #[qproperty(QUrl, config_url, READ, NOTIFY)]
        #[qproperty(bool, config_exists, READ, NOTIFY)]
        type DaemonStatus = super::DaemonStatusRust;

        /// Calls `Save` on the daemon (may start it, as the CLI does).
        #[qinvokable]
        fn save(self: Pin<&mut DaemonStatus>);

        /// Checks again whether the config file exists.
        #[qinvokable]
        fn refresh_config(self: Pin<&mut DaemonStatus>);
    }

    impl cxx_qt::Threading for DaemonStatus {}
    impl cxx_qt::Initialize for DaemonStatus {}
}

/// Backing data of [`qobject::DaemonStatus`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // independent flags for QML
pub struct DaemonStatusRust {
    state_kind: QString,
    state_text: QString,
    buffered_time: QString,
    buffered_size: QString,
    error_text: QString,
    wake_phrase: QString,
    wake_phrase_model: QString,
    saving: bool,
    last_clip: QString,
    last_failure: QString,
    tray_text: QString,
    active: bool,
    can_save: bool,
    config_path: QString,
    config_url: QUrl,
    config_exists: bool,
    ui: UiState,
    config_file: Option<PathBuf>,
}

/// Sets a read-only property and emits its `…Changed` signal if the value
/// changed. cxx-qt generates setters only for writable properties, and QML
/// must not write these.
macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}

impl cxx_qt::Initialize for qobject::DaemonStatus {
    fn initialize(mut self: Pin<&mut Self>) {
        let file = config_path(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        );
        let (path, url) = match &file {
            Some(file) => {
                let path = QString::from(file.to_string_lossy().as_ref());
                let url = QUrl::from_local_file(&path);
                (path, url)
            }
            None => (
                QString::from("unknown (neither XDG_CONFIG_HOME nor HOME is set)"),
                QUrl::default(),
            ),
        };
        self.as_mut().rust_mut().config_file = file;
        set!(self, config_path, config_path_changed, path);
        set!(self, config_url, config_url_changed, url);
        self.as_mut().refresh_config();
        self.as_mut().apply_view();

        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let reason = zbus::block_on(async {
                let conn = match zbus::Connection::session().await {
                    Ok(conn) => conn,
                    Err(e) => return format!("cannot connect to the session bus: {e}"),
                };
                let queue = |event: Event| thread.queue(move |obj| obj.apply(event)).is_ok();
                match watch::watch(&conn, queue).await {
                    Ok(()) => "the session bus connection closed".to_owned(),
                    Err(e) => format!("cannot watch the daemon: {e}"),
                }
            });
            // Fails only if the window is gone, and then nobody needs to know.
            let _ = thread.queue(move |obj| obj.apply(Event::Unreachable(reason)));
        });
    }
}

impl qobject::DaemonStatus {
    fn save(mut self: Pin<&mut Self>) {
        if self.rust().ui.saving {
            return;
        }
        self.as_mut().apply(Event::SaveStarted);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = zbus::block_on(watch::save_on_session_bus());
            let _ = thread.queue(move |obj| obj.apply(Event::SaveReturned(result)));
        });
    }

    fn refresh_config(mut self: Pin<&mut Self>) {
        let exists = self
            .rust()
            .config_file
            .as_ref()
            .is_some_and(|f| f.is_file());
        set!(self, config_exists, config_exists_changed, exists);
    }

    fn apply(mut self: Pin<&mut Self>, event: Event) {
        self.as_mut().rust_mut().ui.apply(event);
        self.apply_view();
    }

    fn apply_view(mut self: Pin<&mut Self>) {
        let v = view(&self.rust().ui);
        set!(
            self,
            tray_text,
            tray_text_changed,
            QString::from(&v.tray_text)
        );
        set!(self, active, active_changed, v.active);
        set!(self, can_save, can_save_changed, v.can_save);
        set!(
            self,
            state_kind,
            state_kind_changed,
            QString::from(v.state_kind.name())
        );
        set!(
            self,
            state_text,
            state_text_changed,
            QString::from(&v.state_text)
        );
        set!(
            self,
            buffered_time,
            buffered_time_changed,
            QString::from(&v.buffered_time)
        );
        set!(
            self,
            buffered_size,
            buffered_size_changed,
            QString::from(&v.buffered_size)
        );
        set!(
            self,
            error_text,
            error_text_changed,
            QString::from(&v.error_text)
        );
        set!(
            self,
            wake_phrase,
            wake_phrase_changed,
            QString::from(&v.wake_phrase)
        );
        set!(
            self,
            wake_phrase_model,
            wake_phrase_model_changed,
            QString::from(&v.wake_phrase_model)
        );
        set!(self, saving, saving_changed, v.saving);
        set!(
            self,
            last_clip,
            last_clip_changed,
            QString::from(&v.last_clip)
        );
        set!(
            self,
            last_failure,
            last_failure_changed,
            QString::from(&v.last_failure)
        );
    }
}
