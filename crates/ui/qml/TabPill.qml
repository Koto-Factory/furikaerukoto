// One tab in the header: a pill, filled when current.
import QtQuick
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: tab

    property bool current: false

    implicitWidth: Theme.tabWidth
    implicitHeight: Theme.tabHeight
    activeFocusOnTab: true
    hoverEnabled: true
    Accessible.role: Accessible.PageTab

    background: Rectangle {
        radius: height / 2
        color: tab.current ? Theme.text : "transparent"
        border.width: Theme.borderWidth
        border.color: tab.current || tab.visualFocus ? Theme.text
            : tab.hovered ? Theme.glassBorderStrong : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    contentItem: Text {
        text: tab.text
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeButton
        font.weight: tab.current ? Theme.weightHeavy : Theme.weightMedium
        color: tab.current ? Theme.background : tab.hovered ? Theme.text : Theme.textMuted
    }
}
