// One setting with its control: label and note on the left, the control
// (the row's child) on the right.
import QtQuick

GlassPanel {
    id: row

    property string text: ""
    property string note: ""
    // Replaces the note when set.
    property string error: ""
    default property alias control: holder.data

    implicitHeight: Math.max(texts.implicitHeight, holder.height) + 2 * Theme.sectionGap
    opacity: enabled ? 1 : Theme.disabledOpacity

    Column {
        id: texts
        anchors.left: parent.left
        anchors.leftMargin: Theme.sectionGap
        anchors.right: holder.left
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

    Row {
        id: holder
        anchors.right: parent.right
        anchors.rightMargin: Theme.sectionGap
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.smallSpacing
    }
}
