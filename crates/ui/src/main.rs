//! `furikaerukoto-ui`: the furikaerukoto window (ADR 0008). A thin client of
//! the daemon (ADR 0001); it never captures clips. It reads the clip folder
//! itself and renames or trashes clips the user picks (ADR 0009).
//!
//! `--popup` runs the popup process instead of the window: the save popup on
//! real saves (ADR 0013). `--demo` fills the library with sample clips,
//! `--demo-popup` shows a preview of the save popup.
//! `--screenshot PATH` saves what the window shows as a PNG and quits.

#![warn(clippy::pedantic)]

mod bridge;
mod clip_ops;
mod dbus;
mod demo;
mod file_manager;
mod follow;
mod library;
mod library_bridge;
mod model;
mod popup;
mod popup_bridge;
mod popup_host;
mod scan;
#[cfg(test)]
mod test_bus;
mod thumbs;
mod time;
mod trash;
mod watch;

use cxx_qt_lib::{
    QGuiApplication, QMap, QMapPair_QString_QVariant, QQmlApplicationEngine, QString, QUrl,
    QVariant,
};

use crate::demo::Mode;

/// App ID: matches the bus name and `fyi.yoroi.Furikaerukoto.desktop`
/// (ADRs 0001 and 0005).
const APP_ID: &str = "fyi.yoroi.Furikaerukoto";
const QML_ROOT: &str = "qrc:/qt/qml/fyi/yoroi/Furikaerukoto/qml/";

fn main() {
    let mode = match Mode::from_args(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(arg) => {
            eprintln!(
                "furikaerukoto-ui: unknown argument {arg:?} (known: --popup, --demo, --demo-popup, --screenshot PATH)"
            );
            std::process::exit(2);
        }
    };
    mode.clone().install();

    // SPIKE #81: FURIKAERUKOTO_SPIKE_TRAY=1 loads SpikeTray.qml.
    let spike_tray = std::env::var_os("FURIKAERUKOTO_SPIKE_TRAY").is_some();
    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();

    QGuiApplication::set_desktop_file_name(&QString::from(APP_ID));
    if let Some(mut app) = app.as_mut() {
        app.as_mut()
            .set_application_name(&QString::from("furikaerukoto"));
        app.as_mut()
            .set_organization_domain(&QString::from("yoroi.fyi"));
        app.as_mut()
            .set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }

    let root = if spike_tray {
        "SpikeTray.qml"
    } else if mode.popup {
        "PopupHost.qml"
    } else if mode.demo_popup {
        "PopupPreview.qml"
    } else {
        "Main.qml"
    };
    if let Some(mut engine) = engine.as_mut() {
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| {
                eprintln!("furikaerukoto-ui: cannot load {url}");
                std::process::exit(1);
            })
            .release();
        if let Some(path) = &mode.screenshot {
            let mut props = QMap::<QMapPair_QString_QVariant>::default();
            props.insert(
                QString::from("screenshotPath"),
                QVariant::from(&QString::from(path.as_str())),
            );
            engine.as_mut().set_initial_properties(&props);
        }
        engine.load(&QUrl::from(format!("{QML_ROOT}{root}").as_str()));
    }

    if let Some(app) = app.as_mut() {
        std::process::exit(app.exec());
    }
}
