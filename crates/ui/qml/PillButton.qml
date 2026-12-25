// A full-width pill button with a light border.
import QtQuick
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: button

    property color fill: Theme.accent
    property int textSize: Theme.sizeButton

    implicitHeight: Theme.buttonHeight
    activeFocusOnTab: true
    hoverEnabled: true

    background: Rectangle {
        radius: height / 2
        color: button.down ? Qt.darker(button.fill, 1.3)
            : button.hovered ? Qt.lighter(button.fill, 1.25) : button.fill
        border.width: Theme.borderWidth
        border.color: button.visualFocus ? Theme.accentSoft : Theme.text
        opacity: button.enabled ? 1 : 0.4
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    contentItem: Text {
        text: button.text
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        font.family: Theme.textFamily
        font.pixelSize: button.textSize
        font.weight: Theme.weightHeavy
        color: Theme.text
        opacity: button.enabled ? 1 : 0.4
    }
}
