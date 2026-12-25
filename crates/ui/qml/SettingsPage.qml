// The settings tab: what starts and stops furikaerukoto (#84, ADR 0014).
// The other settings are still only in config.toml.
import QtQuick
import fyi.yoroi.Furikaerukoto

Item {
    id: page

    signal quitClicked()

    Autostart {
        id: autostart
    }

    Component.onCompleted: autostart.refresh()

    Column {
        anchors.top: parent.top
        anchors.topMargin: Theme.pagePadding
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(Theme.settingsWidth, parent.width - 2 * Theme.pagePadding)
        spacing: Theme.sectionGap

        Text {
            text: "settings"
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizeHeading
            color: Theme.text
        }

        SwitchRow {
            width: parent.width
            text: "Start with the desktop"
            note: "Starts in the tray, without this window, and records right away."
            active: autostart.enabled
            error: autostart.error
            onSwitched: on => autostart.turn(on)
        }

        PillButton {
            text: "quit furikaerukoto"
            leftPadding: Theme.panelPadding
            rightPadding: Theme.panelPadding
            fill: Theme.ink
            onClicked: page.quitClicked()
        }
    }
}
