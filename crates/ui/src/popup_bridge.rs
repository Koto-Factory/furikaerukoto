//! `SaveNotice` in the QML module: the texts of the save popup (#68).
//! `--demo-popup` feeds it samples; in the app (ADR 0014; until #83 the popup process,
//! ADR 0013) `follow` feeds it the daemon's `ClipSaved` / `SaveFailed`
//! signals. Everything here is event-driven: D-Bus signals and file-system
//! events (inotify) for the config, no polling.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::Path;
use std::pin::Pin;
use std::sync::mpsc;

use cxx_qt::{CxxQtType, Threading};

use cxx_qt_lib::QString;

use furikaerukoto_core::locations::{config_path, load};

use crate::blur_region::rounded_region;
use crate::demo::{sample_results, sample_screens, sample_source};
use crate::popup::{SaveResult, popup_view};
use crate::popup_follow::{Heard, follow};
use crate::popup_host::{Host, NameChange, save_result};
use crate::recorded::Recorded;
use crate::scan::{clip_facts, watch_target};
use crate::screens_bridge::screens;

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
        #[qproperty(bool, failed, READ, NOTIFY)]
        #[qproperty(QString, title, READ, NOTIFY)]
        #[qproperty(QString, detail, READ, NOTIFY)]
        #[qproperty(QString, place, READ, NOTIFY)]
        type SaveNotice = super::SaveNoticeRust;

        /// Shows sample result `index` (cycling); for the preview only.
        #[qinvokable]
        fn show_sample(self: Pin<&mut SaveNotice>, index: i32);

        /// Follows the daemon's saves and the config (the app). Call
        /// once, after the overlay is known to load.
        #[qinvokable]
        fn follow(self: Pin<&mut SaveNotice>);

        /// Whether the compositor offers layer-shell; without it the
        /// overlay would open as an ordinary window, so there is no popup.
        #[qinvokable]
        fn layer_shell_available(self: &SaveNotice) -> bool;

        /// Whether the compositor blurs behind windows right now
        /// (ADR 0026); the user can turn that off.
        #[qinvokable]
        fn blur_available(self: &SaveNotice) -> bool;

        /// Blurs behind the window called `window` (its `objectName`), in
        /// the shape of a rounded card of this size, scaled around its
        /// centre. Shown with the window's next frame.
        #[qinvokable]
        fn blur_behind(
            self: &SaveNotice,
            window: &QString,
            width: i32,
            height: i32,
            radius: i32,
            scale: f64,
        );

        /// Removes the blur again; call it before the window hides.
        #[qinvokable]
        fn clear_blur(self: &SaveNotice);

        /// The config file or its folder changed: read `[popup]` again.
        #[qinvokable]
        fn config_changed(self: Pin<&mut SaveNotice>);

        /// A new result arrived; the popup shows itself.
        #[qsignal]
        fn arrived(self: Pin<&mut SaveNotice>);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/config_watcher.h");
        /// Watches `dir` and `file` (empty: not) and calls `configChanged`
        /// on the Qt thread on every change. The watcher is a child of
        /// `notice`.
        fn watch_config(notice: Pin<&mut SaveNotice>, dir: &QString, file: &QString);

        include!("furikaerukoto-ui/cpp/layer_shell.h");
        /// One Wayland registry roundtrip: is `zwlr_layer_shell_v1` there?
        fn compositor_has_layer_shell() -> bool;

        include!("furikaerukoto-ui/cpp/background_blur.h");
        /// Is `ext-background-effect-v1` there, with blur on?
        fn compositor_blurs() -> bool;
        /// Blurs behind the window in `rects` (x, y, width, height each).
        fn set_background_blur(window: &QString, rects: &[i32]);
        fn clear_background_blur();
    }

    impl cxx_qt::Threading for SaveNotice {}
}

/// Backing data of [`qobject::SaveNotice`].
#[derive(Default)]
pub struct SaveNoticeRust {
    failed: bool,
    title: QString,
    detail: QString,
    place: QString,
    /// The screen the next result's clip shows.
    recorded: Recorded,
    /// Whether saves are shown.
    host: Host,
    /// Takes and gives up the popup's bus name; set once `follow` ran.
    names: Option<mpsc::Sender<NameChange>>,
}

macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}

impl qobject::SaveNotice {
    fn show_sample(mut self: Pin<&mut Self>, index: i32) {
        self.as_mut()
            .rust_mut()
            .recorded
            .follow(Some(&sample_source()), sample_screens);
        let home = std::env::var("HOME").ok();
        let dir = format!("{}/Videos/Clips", home.as_deref().unwrap_or(""));
        let samples = sample_results(&dir);
        let i = usize::try_from(index).unwrap_or(0) % samples.len();
        self.show(&samples[i], home.as_deref());
    }

    fn show(mut self: Pin<&mut Self>, result: &SaveResult, home: Option<&str>) {
        let v = popup_view(result, self.rust().recorded.name(), home);
        set!(self, failed, failed_changed, v.failed);
        set!(self, title, title_changed, QString::from(&v.title));
        set!(self, detail, detail_changed, QString::from(&v.detail));
        set!(self, place, place_changed, QString::from(&v.place));
        self.arrived();
    }
}

impl qobject::SaveNotice {
    fn follow(mut self: Pin<&mut Self>) {
        if self.rust().names.is_some() {
            return;
        }
        let (names, changes) = mpsc::channel();
        self.as_mut().rust_mut().names = Some(names);
        self.as_mut().config_changed();

        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let connect = zbus::Connection::session();
            let followed = zbus::block_on(follow(connect, changes, |heard| {
                let event = match heard {
                    Heard::Following => {
                        return thread.queue(|notice| notice.set_following(true)).is_ok();
                    }
                    Heard::Event(event) => event,
                };
                // Queued in the order of the signals: the last source before
                // a clip is the clip's (ADR 0029).
                if let Some(source) = event.source() {
                    let source = source.cloned();
                    return thread
                        .queue(move |mut notice| {
                            let recorded = &mut notice.as_mut().rust_mut().recorded;
                            recorded.follow(source.as_ref(), screens);
                        })
                        .is_ok();
                }
                // The file is complete once `ClipSaved` is sent (ADR 0009).
                match save_result(&event, clip_facts) {
                    Some(result) => thread.queue(move |notice| notice.deliver(&result)).is_ok(),
                    None => true,
                }
            }));
            // The app and its recording go on without the popup (ADR 0014).
            if let Err(reason) = followed {
                eprintln!(
                    "furikaerukoto-ui: popup: {reason}; no popup, notifications report saves"
                );
                let _ = thread.queue(|notice| notice.set_following(false));
            }
        });
    }

    fn set_following(mut self: Pin<&mut Self>, following: bool) {
        let change = self.as_mut().rust_mut().host.following(following);
        self.change_name(change);
    }

    /// Has the popup's bus name taken or given up, off the Qt thread.
    fn change_name(&self, change: Option<NameChange>) {
        if let (Some(change), Some(names)) = (change, &self.rust().names) {
            // Fails only without a connection, and then nobody owns the name.
            let _ = names.send(change);
        }
    }

    #[allow(clippy::unused_self)]
    fn layer_shell_available(&self) -> bool {
        qobject::compositor_has_layer_shell()
    }

    #[allow(clippy::unused_self)]
    fn blur_available(&self) -> bool {
        qobject::compositor_blurs()
    }

    #[allow(clippy::unused_self)]
    fn blur_behind(&self, window: &QString, width: i32, height: i32, radius: i32, scale: f64) {
        qobject::set_background_blur(window, &rounded_region(width, height, radius, scale));
    }

    #[allow(clippy::unused_self)]
    fn clear_blur(&self) {
        qobject::clear_background_blur();
    }

    /// Shows a save result, if the popup is on.
    fn deliver(self: Pin<&mut Self>, result: &SaveResult) {
        if self.rust().host.shows() {
            let home = std::env::var("HOME").ok();
            self.show(result, home.as_deref());
        }
    }

    fn config_changed(mut self: Pin<&mut Self>) {
        let path = config_path(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        );
        // Aimed before reading, so a change right after the read is seen.
        let dir = path
            .as_deref()
            .and_then(Path::parent)
            .and_then(watch_target);
        let file = path.as_deref().filter(|p| p.is_file());
        let as_qstring = |p: Option<&Path>| QString::from(p.and_then(Path::to_str).unwrap_or(""));
        qobject::watch_config(
            self.as_mut(),
            &as_qstring(dir.as_deref()),
            &as_qstring(file),
        );

        let enabled = match path.as_deref().map(load) {
            Some(Ok(config)) => Some(config.popup.enabled),
            Some(Err(e)) => {
                eprintln!("furikaerukoto-ui: popup: {e}; keeping the last setting");
                None
            }
            None => None,
        };

        let change = self.as_mut().rust_mut().host.config(enabled);
        if change == Some(NameChange::Release) {
            eprintln!("furikaerukoto-ui: popup off ([popup] enabled = false)");
        }
        self.change_name(change);
    }
}
