//! Builds the cxx-qt bridges and the QML module `fyi.yoroi.Furikaerukoto`
//! (QML files and fonts compiled into the binary as Qt resources).

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

const QML: [&str; 34] = [
    "qml/App.qml",
    "qml/Main.qml",
    "qml/AppHeader.qml",
    "qml/TabPill.qml",
    "qml/WindowButton.qml",
    "qml/ResizeEdges.qml",
    "qml/PillButton.qml",
    "qml/GlassPanel.qml",
    "qml/DotBackground.qml",
    "qml/Logo.qml",
    "qml/PlayBadge.qml",
    "qml/Thumbnail.qml",
    "qml/ClipCard.qml",
    "qml/DetailsPanel.qml",
    "qml/DetailRow.qml",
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

fn main() {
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
        ])
        .cpp_files([
            "cpp/folder_watcher.cpp",
            "cpp/desktop.cpp",
            "cpp/config_watcher.cpp",
            "cpp/autostart_watcher.cpp",
            "cpp/layer_shell.cpp",
            "cpp/app_support.cpp",
            "cpp/model_download.cpp",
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
        ])
        .build();
    // The popup's layer-shell check (cpp/layer_shell.cpp, #70).
    println!("cargo:rustc-link-lib=wayland-client");
}
