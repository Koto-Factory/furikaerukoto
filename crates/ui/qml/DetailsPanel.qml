// The selected clip: name (click or F2 to rename), preview, facts and
// actions.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Layouts

GlassPanel {
    id: panel

    property var entry: null
    // Shown under the name, e.g. why a rename failed.
    property string errorText: ""
    property bool editing: false

    signal playRequested(string path)
    signal trimRequested(string path)
    signal copyRequested(string path)
    signal showRequested(string path)
    signal renameRequested(string path, string name)
    signal trashRequested(string path)

    // Edits the name in place; Enter renames, Esc cancels.
    function startEditing() {
        if (entry === null)
            return;
        nameField.text = entry.named ? entry.name : "";
        editing = true;
        nameField.forceActiveFocus();
        nameField.selectAll();
    }

    onEntryChanged: editing = false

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
            visible: !panel.editing
            text: panel.entry ? panel.entry.name : ""
            elide: Text.ElideRight
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizePanelHeading
            color: panel.entry && panel.entry.named ? Theme.text : Theme.textMuted

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.IBeamCursor
                onClicked: panel.startEditing()
            }
        }
        Controls.TextField {
            id: nameField
            Layout.fillWidth: true
            visible: panel.editing
            placeholderText: "name this clip"
            placeholderTextColor: Theme.textMuted
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizePanelHeading
            color: Theme.text
            selectionColor: Theme.accent
            selectedTextColor: Theme.text
            leftPadding: Theme.smallSpacing
            rightPadding: Theme.smallSpacing
            background: Rectangle {
                radius: Theme.radiusThumb
                color: Theme.panel
                border.width: Theme.hairline
                border.color: Theme.accentSoft
            }
            onAccepted: panel.renameRequested(panel.entry.path, text)
            Keys.onEscapePressed: event => {
                panel.editing = false;
                event.accepted = true;
            }
            onActiveFocusChanged: if (!activeFocus) panel.editing = false
        }
        Text {
            Layout.fillWidth: true
            visible: panel.errorText !== ""
            text: panel.errorText
            wrapMode: Text.Wrap
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeLabel
            font.weight: Theme.weightBold
            color: Theme.danger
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
            Controls.AbstractButton {
                id: trashButton
                Layout.alignment: Qt.AlignHCenter
                text: "move to trash"
                hoverEnabled: true
                activeFocusOnTab: true
                onClicked: panel.trashRequested(panel.entry.path)
                contentItem: Text {
                    text: trashButton.text
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeLabel
                    font.weight: Theme.weightBold
                    font.underline: trashButton.visualFocus
                    color: trashButton.hovered || trashButton.visualFocus ? Theme.danger : Theme.textMuted
                }
            }
        }
    }
}
