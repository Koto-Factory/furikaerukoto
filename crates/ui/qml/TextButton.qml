// A small button that is only text, for actions that remove a clip.
import QtQuick
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: button

    hoverEnabled: true
    activeFocusOnTab: true
    contentItem: Text {
        text: button.text
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeLabel
        font.weight: Theme.weightBold
        font.underline: button.visualFocus
        color: button.hovered || button.visualFocus ? Theme.danger : Theme.textMuted
    }
}
