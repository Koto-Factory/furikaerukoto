//! `Autostart` in the QML module: the "Start with the desktop" setting
//! (#84, ADR 0014). The autostart entry itself is the setting: nothing else
//! stores it, so it always shows what the desktop will do, also when the
//! desktop's own settings change the file.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::{Path, PathBuf};
use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use furikaerukoto_core::autostart;

use crate::autostart_file::{read, turn_off, turn_on};
use crate::program::current_program;
use crate::scan::watch_target;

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
        #[qproperty(bool, enabled, READ, NOTIFY)]
        #[qproperty(QString, error, READ, NOTIFY)]
        type Autostart = super::AutostartRust;

        /// Reads the entry and follows it from now on; also called on every
        /// change of the file or its folder.
        #[qinvokable]
        fn refresh(self: Pin<&mut Autostart>);

        /// Writes or removes the entry.
        #[qinvokable]
        fn turn(self: Pin<&mut Autostart>, on: bool);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/autostart_watcher.h");
        /// Watches `dir` and `file` (empty: not) and calls `refresh` on the
        /// Qt thread on every change.
        fn watch_autostart(autostart: Pin<&mut Autostart>, dir: &QString, file: &QString);
    }
}

/// Backing data of [`qobject::Autostart`].
#[derive(Default)]
pub struct AutostartRust {
    enabled: bool,
    /// Why the last change or read failed; empty otherwise.
    error: QString,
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

fn entry_path() -> Option<PathBuf> {
    autostart::path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

impl qobject::Autostart {
    fn refresh(mut self: Pin<&mut Self>) {
        let Some(path) = entry_path() else {
            self.failed("HOME is not set");
            return;
        };
        // Aimed before reading, so a change right after the read is seen.
        let as_qstring = |p: Option<&Path>| QString::from(p.and_then(Path::to_str).unwrap_or(""));
        let dir = path.parent().and_then(watch_target);
        let file = Some(path.as_path()).filter(|p| p.is_file());
        qobject::watch_autostart(
            self.as_mut(),
            &as_qstring(dir.as_deref()),
            &as_qstring(file),
        );
        match read(&path) {
            Ok(on) => {
                set!(self, enabled, enabled_changed, on);
                set!(self, error, error_changed, QString::default());
            }
            Err(e) => self.failed(&format!("Cannot read {}: {e}", path.display())),
        }
    }

    fn turn(mut self: Pin<&mut Self>, on: bool) {
        let Some(path) = entry_path() else {
            self.failed("HOME is not set");
            return;
        };
        let changed = if on {
            current_program().and_then(|program| turn_on(&path, &program))
        } else {
            turn_off(&path)
        };
        // What the file says now, whatever was asked for.
        self.as_mut().refresh();
        if let Err(e) = changed {
            self.failed(&format!("Cannot change it: {e}"));
        }
    }

    fn failed(mut self: Pin<&mut Self>, message: &str) {
        eprintln!("furikaerukoto-ui: start with the desktop: {message}");
        set!(self, error, error_changed, QString::from(message));
    }
}
