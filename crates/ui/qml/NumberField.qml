// A number with its unit. Reports a new number when editing is finished
// (`entered`), not per key; Escape brings the old one back.
import QtQuick
import QtQuick.Controls.Basic as Controls

Row {
    id: number

    property string name: ""
    property int value: 0
    property string unit: ""
    // Why the number entered was refused. The field keeps it until then.
    property string error: ""

    signal entered(int value)

    function reset() {
        field.text = number.value;
    }
    onValueChanged: reset()
    onErrorChanged: if (error === "") reset()
    Component.onCompleted: reset()

    spacing: Theme.smallSpacing

    Controls.TextField {
        id: field

        width: Theme.numberWidth
        height: Theme.controlHeight
        horizontalAlignment: Text.AlignRight
        verticalAlignment: Text.AlignVCenter
        leftPadding: Theme.spacing
        rightPadding: Theme.spacing
        selectByMouse: true
        inputMethodHints: Qt.ImhDigitsOnly
        validator: RegularExpressionValidator { regularExpression: /[0-9]{1,7}/ }
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeBody
        font.weight: Theme.weightHeavy
        color: Theme.text
        selectionColor: Theme.accentSoft
        Accessible.name: number.name + (number.unit !== "" ? ", " + number.unit : "")
        Accessible.description: number.error

        onEditingFinished: {
            const entered = parseInt(text, 10);
            if (entered !== number.value)
                number.entered(entered);
            else
                number.reset();
        }
        // An empty field is not finished editing.
        onActiveFocusChanged: if (!activeFocus && text === "") number.reset()
        Keys.onEscapePressed: number.reset()

        background: Rectangle {
            radius: height / 2
            color: Theme.ink
            border.width: Theme.borderWidth
            border.color: number.error !== "" ? Theme.danger
                : field.activeFocus ? Theme.text
                : field.hovered ? Theme.accentSoft : Theme.accent
        }
    }

    Text {
        anchors.verticalCenter: parent.verticalCenter
        text: number.unit
        visible: text !== ""
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeBody
        font.weight: Theme.weightMedium
        color: Theme.textMuted
    }
}
