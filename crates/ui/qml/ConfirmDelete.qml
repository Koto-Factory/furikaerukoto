// "are you sure?" before a clip is deleted for good (ADR 0030). It keeps the
// clip it was opened for, whatever happens to the library behind it.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Layouts

Controls.Popup {
    id: popup

    property string path: ""
    property string name: ""
    // The window's corners: the scrim is outside its rounded mask.
    property int windowRadius: 0

    signal confirmed(string path)

    function ask(clip) {
        path = clip.path;
        name = clip.name;
        open();
    }

    parent: Controls.Overlay.overlay
    anchors.centerIn: parent
    width: Theme.dialogWidth
    padding: Theme.panelPadding
    modal: true
    focus: true
    closePolicy: Controls.Popup.CloseOnEscape | Controls.Popup.CloseOnPressOutside
    onAboutToShow: cancelButton.forceActiveFocus()

    Controls.Overlay.modal: Rectangle {
        radius: popup.windowRadius
        color: Theme.scrim
    }

    background: Rectangle {
        radius: Theme.radiusPanel
        color: Theme.panel
        border.width: Theme.hairline
        border.color: Theme.glassBorderStrong
    }

    contentItem: ColumnLayout {
        spacing: Theme.spacing
        Accessible.role: Accessible.Dialog
        Accessible.name: heading.text
        Accessible.description: message.text

        Text {
            id: heading
            text: "are you sure?"
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizePanelHeading
            color: Theme.text
            Accessible.role: Accessible.Heading
        }
        Text {
            id: message
            Layout.fillWidth: true
            text: "\"" + popup.name + "\" will be deleted forever. this can't be undone."
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeBody
            font.weight: Theme.weightBold
            color: Theme.textMuted
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: Theme.smallSpacing
            spacing: Theme.spacing
            uniformCellSizes: true

            PillButton {
                id: cancelButton
                objectName: "cancelDelete"
                Layout.fillWidth: true
                focus: true
                text: "cancel"
                fill: Theme.accent
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: popup.close()
            }
            PillButton {
                id: deleteButton
                objectName: "confirmDelete"
                Layout.fillWidth: true
                text: "delete forever"
                fill: Theme.ink
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: {
                    popup.close();
                    popup.confirmed(popup.path);
                }
            }
        }
    }
}
