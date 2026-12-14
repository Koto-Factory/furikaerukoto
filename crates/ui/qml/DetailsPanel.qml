// The selected clip: name, preview, facts and actions.
import QtQuick
import QtQuick.Layouts

GlassPanel {
    id: panel

    property var entry: null

    signal playRequested(string path)
    signal trimRequested(string path)
    signal copyRequested(string path)
    signal showRequested(string path)

    cornerRadius: Theme.radiusPanel
    implicitWidth: Theme.panelWidth
    implicitHeight: layout.implicitHeight + 2 * Theme.panelPadding

    ColumnLayout {
        id: layout
        anchors.fill: parent
        anchors.margins: Theme.panelPadding
        spacing: Theme.spacing
        visible: panel.entry !== null

        Text {
            text: "selected"
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeLabel
            font.weight: Theme.weightBold
            color: Theme.textMuted
        }
        Text {
            Layout.fillWidth: true
            text: panel.entry ? panel.entry.name : ""
            elide: Text.ElideRight
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizePanelHeading
            color: panel.entry && panel.entry.named ? Theme.text : Theme.textMuted
        }

        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: width * Theme.thumbHeight / Theme.thumbWidth
            Layout.topMargin: Theme.tinySpacing

            Thumbnail {
                anchors.fill: parent
                seed: panel.entry ? panel.entry.path : ""
                source: panel.entry ? panel.entry.thumbnail : ""
                cornerRadius: Theme.radiusThumb + 2
            }
            PlayBadge {
                anchors.centerIn: parent
                width: Theme.playBadgeSize * 1.3
                height: width
                highlighted: previewPlay.containsMouse
                MouseArea {
                    id: previewPlay
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: panel.playRequested(panel.entry.path)
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0
            DetailRow { label: "saved"; value: panel.entry ? panel.entry.saved : "" }
            DetailRow { label: "length"; value: panel.entry ? panel.entry.length : "" }
            DetailRow { label: "size"; value: panel.entry ? panel.entry.size : "" }
            DetailRow { label: "video"; value: panel.entry ? panel.entry.video : "" }
            DetailRow { label: "audio"; value: panel.entry ? panel.entry.audio : "" }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.topMargin: Theme.smallSpacing
            spacing: Theme.spacing

            PillButton {
                Layout.fillWidth: true
                text: "trim"
                fill: Theme.accent
                onClicked: panel.trimRequested(panel.entry.path)
            }
            PillButton {
                Layout.fillWidth: true
                text: "copy file"
                fill: Theme.ink
                onClicked: panel.copyRequested(panel.entry.path)
            }
            PillButton {
                Layout.fillWidth: true
                text: "show in folder"
                fill: Theme.panel
                onClicked: panel.showRequested(panel.entry.path)
            }
        }
    }
}
