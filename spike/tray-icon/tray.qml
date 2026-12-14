import QtQuick
import Qt.labs.platform as P
QtObject {
    property int secs: 0
    property Timer t: Timer { interval: 1000; running: true; repeat: true; onTriggered: { secs++; status.text = "Recording · " + secs + " s" } }
    property var trayObj: P.SystemTrayIcon {
        id: tray
        visible: true
        icon.name: "media-record"
        tooltip: "furikaerukoto"
        Component.onCompleted: console.log("available", available, "supportsMessages", supportsMessages)
        onActivated: (reason) => console.log("activated", reason)
        menu: P.Menu {
            P.MenuItem { id: status; text: "Recording · 0 s"; enabled: false }
            P.MenuItem { text: "Pause recording"; checkable: true; onCheckedChanged: console.log("pause", checked) }
            P.MenuItem { text: "Save clip"; onTriggered: console.log("save") }
            P.MenuSeparator {}
            P.MenuItem { text: "Quit"; onTriggered: Qt.quit() }
        }
    }
}
