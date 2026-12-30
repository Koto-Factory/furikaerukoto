// Something the settings page has to say, with one button.
import QtQuick

GlassPanel {
    id: banner

    property string text: ""
    property string note: ""
    property bool bad: false
    property string action: ""
    property bool actionEnabled: true

    signal triggered()

    solid: true
    border.color: bad ? Theme.danger : Theme.accentSoft
    implicitHeight: Math.max(texts.implicitHeight, button.height) + 2 * Theme.sectionGap

    Column {
        id: texts
        anchors.left: parent.left
        anchors.leftMargin: Theme.sectionGap
        anchors.right: button.left
        anchors.rightMargin: Theme.sectionGap
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.tinySpacing

        Text {
            width: parent.width
            text: banner.text
            wrapMode: Text.Wrap
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeButton
            font.weight: Theme.weightHeavy
            color: banner.bad ? Theme.danger : Theme.text
        }
        Text {
            width: parent.width
            text: banner.note
            visible: text !== ""
            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeBody
            font.weight: Theme.weightMedium
            color: Theme.textMuted
        }
    }

    PillButton {
        id: button
        anchors.right: parent.right
        anchors.rightMargin: Theme.sectionGap
        anchors.verticalCenter: parent.verticalCenter
        leftPadding: Theme.panelPadding
        rightPadding: Theme.panelPadding
        visible: text !== ""
        text: banner.action
        enabled: banner.actionEnabled
        onClicked: banner.triggered()
    }
}
