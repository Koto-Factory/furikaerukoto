//! `furikaerukoto-ui`: furikaerukoto. A thin client of the daemon (ADR 0001);
//! it never captures clips. It reads the clip folder itself and renames,
//! trashes or deletes the clips the user picks (ADRs 0009 and 0030).
//!
//! Without arguments it is the app (ADR 0014): it lives in the tray, keeps
//! recording on while it runs, shows the save popup (ADR 0013) and opens
//! the window. `--background` starts it without the window (autostart).
//! The window runs in its own process, `--window`, started by the app
//! (ADR 0015).
//!
//! `--demo` fills the "now" tab and the library with samples, `--demo-popup`
//! shows a preview of the save popup, `--screenshot PATH` saves what the
//! window shows as a PNG and quits, `--tab now|clips|settings` picks the tab
//! shown first, `--scheme indigo|mono|forest` the colours. These run the window alone, without the app.

#![warn(clippy::pedantic)]

mod app_bridge;
mod app_bus;
mod appearance_bridge;
mod autostart_file;
mod blur_region;
mod bridge;
mod clip_ops;
mod config_bridge;
mod config_file;
mod dbus;
mod demo;
mod file_manager;
mod follow;
mod icon_file;
mod launch;
mod library;
mod library_bridge;
mod live;
mod mode;
mod model;
mod model_file;
mod now;
mod now_bridge;
mod popup;
mod popup_bridge;
mod popup_follow;
mod popup_host;
mod program;
#[cfg(test)]
mod qml_keys;
mod read_timer;
mod recorded;
mod restart;
mod scan;
mod screens_bridge;
mod set_property;
mod settings_bridge;
mod settings_view;
#[cfg(test)]
mod test_bus;
#[cfg(test)]
mod test_daemon;
mod thumbs;
mod time;
mod trash;
mod wake_bridge;
mod wake_view;
mod watch;
mod window_slot;

use cxx_qt_lib::{
    QGuiApplication, QMap, QMapPair_QString_QVariant, QQmlApplicationEngine, QString, QUrl,
    QVariant,
};
use furikaerukoto_core::log_line;

use crate::mode::{Mode, Role};

/// App ID: matches the bus name and `fyi.yoroi.Furikaerukoto.desktop`
/// (ADRs 0001 and 0005).
const APP_ID: &str = "fyi.yoroi.Furikaerukoto";
const QML_ROOT: &str = "qrc:/qt/qml/fyi/yoroi/Furikaerukoto/qml/";

fn main() {
    let mode = match Mode::from_args(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(arg) => {
            log_line!(
                "furikaerukoto-ui: unknown argument {arg:?} (known: --background, --window, --demo, --demo-popup, --tab now|clips|settings, --scheme indigo|mono|forest, --screenshot PATH)"
            );
            std::process::exit(2);
        }
    };
    mode.clone().install();
    let role = mode.role();
    match role {
        // Before Qt reads the platform theme.
        Role::App { show_window } => {
            // A second launch shows the running app's window (a background
            // one does not, ADR 0018) and ends here, before it builds a tray
            // of its own.
            match app_bridge::claim_app_name(show_window) {
                Ok(true) => {}
                Ok(false) => {
                    log_line!(
                        "furikaerukoto-ui: already running{}",
                        if show_window {
                            "; showed its window"
                        } else {
                            ""
                        }
                    );
                    return;
                }
                Err(e) => {
                    log_line!("furikaerukoto-ui: {e}");
                    std::process::exit(1);
                }
            }
            app_bridge::prepare_app_process();
        }
        Role::Window if mode.window => app_bridge::prepare_window_process(),
        Role::Window | Role::PopupPreview => {}
    }

    let mut app = QGuiApplication::new();
    app_bridge::qt_started();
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

    let root = match role {
        Role::App { .. } => "App.qml",
        Role::Window => "Main.qml",
        Role::PopupPreview => "PopupPreview.qml",
    };
    if let Some(mut engine) = engine.as_mut() {
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| {
                log_line!("furikaerukoto-ui: cannot load {url}");
                std::process::exit(1);
            })
            .release();
        let mut props = QMap::<QMapPair_QString_QVariant>::default();
        if let Some(path) = &mode.screenshot {
            props.insert(
                QString::from("screenshotPath"),
                QVariant::from(&QString::from(path.as_str())),
            );
        }
        if role == Role::Window {
            props.insert(QString::from("currentTab"), QVariant::from(&mode.tab));
        }
        if let Role::App { show_window } = role {
            props.insert(QString::from("showWindow"), QVariant::from(&show_window));
        }
        engine.as_mut().set_initial_properties(&props);
        engine.load(&QUrl::from(format!("{QML_ROOT}{root}").as_str()));
    }

    if let Some(app) = app.as_mut() {
        std::process::exit(app.exec());
    }
}
