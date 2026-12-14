// SPIKE #81 (throwaway, never merged): tray icon + window created and
// destroyed on demand, to measure what an idle app keeps.
import QtQuick
import Qt.labs.platform as P
import fyi.yoroi.Furikaerukoto

Item {
    id: root
    property var win: null
    property int cycles: 0

    Component { id: mainComponent; Main {} }

    function toggle() {
        if (win === null) {
            win = mainComponent.createObject(null);
            win.closing.connect(close => { close.accepted = false; root.toggle(); });
            console.log("spike: window created");
        } else {
            win.destroy();
            win = null;
            cycles++;
            Qt.callLater(gc);
            console.log("spike: window destroyed, cycle", cycles);
        }
    }

    P.SystemTrayIcon {
        visible: true
        icon.source: "file:///usr/share/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg"
        tooltip: "furikaerukoto"
        Component.onCompleted: console.log("spike: tray available", available)
        onActivated: reason => { if (reason === P.SystemTrayIcon.Trigger) root.toggle(); }
        menu: P.Menu {
            P.MenuItem { text: "Open furikaerukoto"; onTriggered: if (root.win === null) root.toggle() }
            P.MenuItem { text: "Quit"; onTriggered: Qt.quit() }
        }
    }
}
