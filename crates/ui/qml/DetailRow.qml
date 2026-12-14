// One label/value row in the details panel, ruled below.
import QtQuick
import QtQuick.Layouts

Item {
    property alias label: labelText.text
    property alias value: valueText.text

    Layout.fillWidth: true
    implicitHeight: labelText.implicitHeight + 2 * Theme.rowPadding + Theme.rowRule

    Text {
        id: labelText
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeBody
        font.weight: Theme.weightBold
        color: Theme.textMuted
    }
    Text {
        id: valueText
        anchors.right: parent.right
        anchors.left: labelText.right
        anchors.leftMargin: Theme.spacing
        anchors.verticalCenter: parent.verticalCenter
        horizontalAlignment: Text.AlignRight
        elide: Text.ElideLeft
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeBody
        font.features: { "tnum": 1 }
        color: Theme.text
    }
    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: Theme.rowRule
        color: Theme.accent
    }
}
