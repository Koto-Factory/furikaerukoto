// One setting that is on or off: label, note and a switch. It shows
// `active` and only reports clicks (`switched`); the owner changes `active`,
// so the switch never claims what did not happen.
import QtQuick
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: row

    property bool active: false
    property string note: ""
    // Replaces the note when set.
    property string error: ""

    signal switched(bool on)

    activeFocusOnTab: true
    hoverEnabled: true
    onClicked: row.switched(!row.active)
    Accessible.role: Accessible.CheckBox
    Accessible.name: row.text
    Accessible.description: noteText.text
    Accessible.checkable: true
    Accessible.checked: row.active

    padding: Theme.sectionGap
    opacity: enabled ? 1 : Theme.disabledOpacity
    implicitHeight: contentItem.implicitHeight + 2 * padding

    background: GlassPanel {
        border.color: row.visualFocus ? Theme.text
            : row.hovered ? Theme.glassBorderStrong : Theme.glassBorder
    }

    contentItem: Item {
        implicitHeight: Math.max(texts.implicitHeight, track.height)

        Column {
            id: texts
            anchors.left: parent.left
            anchors.right: track.left
            anchors.rightMargin: Theme.sectionGap
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.tinySpacing

            Text {
                width: parent.width
                text: row.text
                wrapMode: Text.Wrap
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeButton
                font.weight: Theme.weightHeavy
                color: Theme.text
            }
            Text {
                id: noteText
                width: parent.width
                text: row.error !== "" ? row.error : row.note
                visible: text !== ""
                wrapMode: Text.Wrap
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeBody
                font.weight: Theme.weightMedium
                color: row.error !== "" ? Theme.danger : Theme.textMuted
            }
        }

        Rectangle {
            id: track
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.switchWidth
            height: Theme.switchHeight
            radius: height / 2
            color: row.active ? Theme.accent : Theme.ink
            border.width: Theme.borderWidth
            border.color: row.active ? Theme.text : Theme.accentSoft
            Behavior on color { ColorAnimation { duration: Theme.fast } }

            Rectangle {
                readonly property int gap: 2 * Theme.borderWidth
                anchors.verticalCenter: parent.verticalCenter
                height: parent.height - 2 * gap
                width: height
                radius: height / 2
                x: row.active ? parent.width - width - gap : gap
                color: row.active ? Theme.text : Theme.textMuted
                Behavior on x { NumberAnimation { duration: Theme.fast } }
            }
        }
    }
}
