// A choice between a few values, one pill each. It shows `value` and only
// reports clicks (`chosen`), like SwitchRow.
import QtQuick
import QtQuick.Controls.Basic as Controls

Row {
    id: choice

    // What is chosen here, for screen readers.
    property string name: ""
    // [{ text, value }]
    property var options: []
    property var value
    // The pills do something instead of being a choice; none is current.
    property bool actions: false

    signal chosen(var value)

    // Puts the keyboard on the first pill, if there is one.
    function focusFirst() {
        pills.itemAt(0)?.forceActiveFocus();
    }

    spacing: Theme.tinySpacing

    Repeater {
        id: pills
        model: choice.options

        Controls.AbstractButton {
            id: pill

            required property var modelData
            readonly property bool current: !choice.actions && modelData.value === choice.value

            text: modelData.text
            implicitWidth: label.implicitWidth + 2 * Theme.sectionGap
            implicitHeight: Theme.controlHeight
            activeFocusOnTab: true
            hoverEnabled: true
            onClicked: if (!current) choice.chosen(modelData.value)
            Accessible.role: choice.actions ? Accessible.Button : Accessible.RadioButton
            Accessible.name: choice.name + ": " + text
            Accessible.checkable: !choice.actions
            Accessible.checked: current

            background: Rectangle {
                radius: height / 2
                color: pill.current ? Theme.accent : Theme.ink
                border.width: Theme.borderWidth
                border.color: pill.visualFocus ? Theme.text
                    : pill.current || pill.hovered ? Theme.accentSoft : "transparent"
                Behavior on color { ColorAnimation { duration: Theme.fast } }
            }

            contentItem: Text {
                id: label
                text: pill.text
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeBody
                font.weight: pill.current ? Theme.weightHeavy : Theme.weightMedium
                color: pill.current || pill.hovered ? Theme.text : Theme.textMuted
            }
        }
    }
}
