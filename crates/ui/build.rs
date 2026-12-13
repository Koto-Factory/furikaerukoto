//! Builds the cxx-qt bridge and the QML module `fyi.yoroi.Furikaerukoto`
//! (QML files compiled into the binary as Qt resources).

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("fyi.yoroi.Furikaerukoto").qml_files([
        QmlFile::from("qml/Main.qml"),
        QmlFile::from("qml/StateIndicator.qml"),
        QmlFile::from("qml/Theme.qml").singleton(true),
    ]))
    .files(["src/bridge.rs"])
    .build();
}
