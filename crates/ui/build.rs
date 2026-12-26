//! Builds the cxx-qt bridges and the QML module `fyi.yoroi.Furikaerukoto`
//! (QML files and fonts compiled into the binary as Qt resources).

use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

const QML: [&str; 36] = [
    "qml/App.qml",
    "qml/Main.qml",
    "qml/AppHeader.qml",
    "qml/TabPill.qml",
    "qml/WindowButton.qml",
    "qml/ResizeEdges.qml",
    "qml/PillButton.qml",
    "qml/TextButton.qml",
    "qml/GlassPanel.qml",
    "qml/DotBackground.qml",
    "qml/Logo.qml",
    "qml/PlayBadge.qml",
    "qml/Thumbnail.qml",
    "qml/ClipCard.qml",
    "qml/DetailsPanel.qml",
    "qml/DetailRow.qml",
    "qml/ConfirmDelete.qml",
    "qml/LibraryPage.qml",
    "qml/ClipPlayer.qml",
    "qml/PlayerButton.qml",
    "qml/NowPage.qml",
    "qml/Waveform.qml",
    "qml/DashedBox.qml",
    "qml/SettingsPage.qml",
    "qml/SwitchRow.qml",
    "qml/SettingRow.qml",
    "qml/SettingsSection.qml",
    "qml/ChoicePills.qml",
    "qml/NumberField.qml",
    "qml/SettingsBanner.qml",
    "qml/WakePhraseSection.qml",
    "qml/WakePhraseRow.qml",
    "qml/SaveToast.qml",
    "qml/PopupPreview.qml",
    "qml/SaveOverlay.qml",
    "qml/Screenshot.qml",
];

/// A variable of a pkg-config package.
fn pkg_config(package: &str, variable: &str) -> Option<String> {
    let program = std::env::var("PKG_CONFIG").unwrap_or_else(|_| "pkg-config".into());
    let output = Command::new(program)
        .args([&format!("--variable={variable}"), package])
        .output()
        .ok()?;
    let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !value.is_empty()).then_some(value)
}

/// Generates the client code of `ext-background-effect-v1` (ADR 0026) into
/// `dir`. false if the installed wayland-protocols does not have it.
fn generate_background_effect(dir: &Path) -> bool {
    let Some(protocols) = pkg_config("wayland-protocols", "pkgdatadir") else {
        return false;
    };
    let xml =
        PathBuf::from(protocols).join("staging/ext-background-effect/ext-background-effect-v1.xml");
    println!("cargo:rerun-if-changed={}", xml.display());
    if !xml.is_file() {
        return false;
    }
    let scanner = pkg_config("wayland-scanner", "wayland_scanner")
        .unwrap_or_else(|| "wayland-scanner".into());
    for (kind, file) in [
        ("client-header", "ext-background-effect-v1-client.h"),
        ("private-code", "ext-background-effect-v1-code.h"),
    ] {
        let status = Command::new(&scanner)
            .arg(kind)
            .arg(&xml)
            .arg(dir.join(file))
            .status()
            .expect("cannot run wayland-scanner");
        assert!(
            status.success(),
            "wayland-scanner failed for {}",
            xml.display()
        );
    }
    true
}

fn main() {
    let generated =
        PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo")).join("wayland");
    std::fs::create_dir_all(&generated).expect("cannot create a folder in OUT_DIR");
    if !generate_background_effect(&generated) {
        println!(
            "cargo:warning=no ext-background-effect-v1 (wayland-protocols 1.45 or newer): building without blur behind the save popup"
        );
        // An older build's code must not be found by the C++ side.
        let _ = std::fs::remove_file(generated.join("ext-background-effect-v1-client.h"));
    }
    let module = QmlModule::new("fyi.yoroi.Furikaerukoto")
        .qml_files(QML.map(QmlFile::from))
        .qml_file(QmlFile::from("qml/Theme.qml").singleton(true));
    CxxQtBuilder::new_qml_module(module)
        // The wake phrases' models are downloaded with it (ADRs 0024, 0025).
        .qt_module("Network")
        .files([
            "src/bridge.rs",
            "src/library_bridge.rs",
            "src/now_bridge.rs",
            "src/popup_bridge.rs",
            "src/app_bridge.rs",
            "src/settings_bridge.rs",
            "src/config_bridge.rs",
            "src/wake_bridge.rs",
            "src/appearance_bridge.rs",
            "src/screens_bridge.rs",
        ])
        .include_dir(&generated)
        .cpp_files([
            "cpp/folder_watcher.cpp",
            "cpp/desktop.cpp",
            "cpp/config_watcher.cpp",
            "cpp/autostart_watcher.cpp",
            "cpp/layer_shell.cpp",
            "cpp/background_blur.cpp",
            "cpp/app_support.cpp",
            "cpp/model_download.cpp",
            "cpp/screens.cpp",
        ])
        .qrc_resources([
            "fonts/MPLUSRounded1c-Regular.ttf",
            "fonts/MPLUSRounded1c-Medium.ttf",
            "fonts/MPLUSRounded1c-Bold.ttf",
            "fonts/MPLUSRounded1c-ExtraBold.ttf",
            "fonts/MochiyPopOne-Regular.ttf",
            // The tray icon, rendered from
            // data/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg
            // (`rsvg-convert -w 128 -h 128`): a PNG needs no qt6-svg.
            "icons/tray.png",
            // The same from icons/monochrome.svg and forest.svg (ADR 0028).
            "icons/tray-monochrome.png",
            "icons/tray-forest.png",
        ])
        .build();
    // The popup's layer-shell check (cpp/layer_shell.cpp, #70) and blur
    // (cpp/background_blur.cpp, ADR 0026).
    println!("cargo:rustc-link-lib=wayland-client");
}
