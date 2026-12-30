//! `Appearance` in the QML module: the colour scheme `config.toml` asks for
//! (#129, ADR 0028), and the app icon that goes with it. `Theme` has the one
//! instance of each process.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::{Path, PathBuf};
use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use furikaerukoto_core::log_line;

use furikaerukoto_core::config::{AppearanceConfig, ColorScheme};
use furikaerukoto_core::locations::{config_path, load};

use crate::icon_file::{icon_path, sync};
use crate::mode::Mode;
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
        // As in the file. Right from the start, so nothing is ever drawn in
        // another scheme first.
        #[qproperty(QString, scheme, READ, NOTIFY)]
        #[qproperty(bool, background_pattern, READ, NOTIFY)]
        type Appearance = super::AppearanceRust;

        /// Reads the file and follows it from now on; also called on every
        /// change of the file or its folder. An invalid file changes nothing.
        #[qinvokable]
        fn refresh(self: Pin<&mut Appearance>);

        /// From now on the icon in the user's icon folder follows the scheme
        /// too. Only for the app process.
        #[qinvokable]
        fn keep_icon(self: Pin<&mut Appearance>);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/config_watcher.h");
        /// Watches `dir` and `file` (empty: not) and calls `refresh` on the
        /// Qt thread on every change.
        fn watch_appearance(appearance: Pin<&mut Appearance>, dir: &QString, file: &QString);

        include!("furikaerukoto-ui/cpp/app_support.h");
        /// The icon of this process' windows. `usual`: the one the desktop
        /// shows anyway.
        fn set_window_icon(path: &QString, usual: bool);
    }
}

/// Where the icons are in the Qt resources.
const ICONS: &str = ":/qt/qml/fyi/yoroi/Furikaerukoto/icons/";

/// Backing data of [`qobject::Appearance`].
pub struct AppearanceRust {
    scheme: QString,
    background_pattern: bool,
    keeps_icon: bool,
}

impl Default for AppearanceRust {
    fn default() -> Self {
        let look = forced().or_else(read).unwrap_or_default();
        Self {
            scheme: QString::from(look.color_scheme.id()),
            background_pattern: look.background_pattern,
            keeps_icon: false,
        }
    }
}

fn file() -> Option<PathBuf> {
    config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// What the file says; `None` if it cannot be used. Who shows or acts on the
/// rest of the file reports why.
fn read() -> Option<AppearanceConfig> {
    Some(load(&file()?).ok()?.appearance)
}

/// What `--scheme` asks for, with its pattern. It holds, whatever the file
/// says.
fn forced() -> Option<AppearanceConfig> {
    Mode::current().scheme.map(|color_scheme| AppearanceConfig {
        color_scheme,
        ..AppearanceConfig::default()
    })
}

impl qobject::Appearance {
    fn refresh(mut self: Pin<&mut Self>) {
        let look = if let Some(look) = forced() {
            Some(look)
        } else {
            // Aimed before reading, so a change right after the read is seen.
            self.as_mut().watch();
            read()
        };
        let Some(look) = look else {
            return;
        };
        if self.rust().background_pattern != look.background_pattern {
            self.as_mut().rust_mut().background_pattern = look.background_pattern;
            self.as_mut().background_pattern_changed();
        }
        let scheme = look.color_scheme;
        let id = QString::from(scheme.id());
        if self.rust().scheme != id {
            self.as_mut().rust_mut().scheme = id;
            self.as_mut().scheme_changed();
        }
        let icon = match scheme {
            ColorScheme::Indigo => "tray.png",
            ColorScheme::Mono => "tray-mono.png",
            ColorScheme::Forest => "tray-forest.png",
        };
        qobject::set_window_icon(
            &QString::from(&format!("{ICONS}{icon}")),
            scheme == ColorScheme::default(),
        );
        if self.rust().keeps_icon {
            sync_icon(scheme);
        }
    }

    fn watch(self: Pin<&mut Self>) {
        let Some(path) = file() else {
            return;
        };
        let as_qstring = |p: Option<&Path>| QString::from(p.and_then(Path::to_str).unwrap_or(""));
        let dir = path.parent().and_then(watch_target);
        let watched = Some(path.as_path()).filter(|p| p.is_file());
        qobject::watch_appearance(self, &as_qstring(dir.as_deref()), &as_qstring(watched));
    }

    fn keep_icon(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().keeps_icon = true;
        self.refresh();
    }
}

fn sync_icon(scheme: ColorScheme) {
    let Some(path) = icon_path(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME")) else {
        return;
    };
    match sync(&path, scheme) {
        Ok(true) => log_line!("furikaerukoto-ui: icon: {} is now {scheme}", path.display()),
        Ok(false) => {}
        Err(e) => log_line!("furikaerukoto-ui: icon: {}: {e}", path.display()),
    }
}
