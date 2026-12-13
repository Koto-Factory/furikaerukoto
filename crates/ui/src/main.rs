//! `furikaerukoto-ui`: Kirigami status and settings window. A thin D-Bus
//! client of the daemon (ADR 0001); it never captures or writes clips.

#![warn(clippy::pedantic)]

mod bridge;
mod config;
mod dbus;
mod follow;
mod model;
mod watch;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

/// App ID: matches the bus name and `fyi.yoroi.Furikaerukoto.desktop`
/// (ADRs 0001 and 0005).
const APP_ID: &str = "fyi.yoroi.Furikaerukoto";
const MAIN_QML: &str = "qrc:/qt/qml/fyi/yoroi/Furikaerukoto/qml/Main.qml";

fn main() {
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

    if let Some(mut engine) = engine.as_mut() {
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| {
                eprintln!("furikaerukoto-ui: cannot load {url}");
                std::process::exit(1);
            })
            .release();
        engine.load(&QUrl::from(MAIN_QML));
    }

    if let Some(app) = app.as_mut() {
        std::process::exit(app.exec());
    }
}
