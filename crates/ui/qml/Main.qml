// The status and settings window. Layout only: every colour and size comes
// from Theme, every text about the daemon from DaemonStatus.
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import fyi.yoroi.Furikaerukoto

Kirigami.ApplicationWindow {
    id: root

    title: "furikaerukoto"
    width: Theme.windowWidth
    height: Theme.windowHeight
    minimumWidth: Theme.windowMinimumWidth
    minimumHeight: Theme.windowMinimumHeight

    // The config file may be created while the window is open.
    onActiveChanged: if (active) daemon.refreshConfig()

    DaemonStatus {
        id: daemon
    }

    Kirigami.Action {
        id: saveAction
        text: daemon.saving ? "Saving…" : "Save clip"
        icon.name: "document-save"
        enabled: !daemon.saving
        onTriggered: daemon.save()
    }

    pageStack.initialPage: Kirigami.ScrollablePage {
        title: "furikaerukoto"

        ColumnLayout {
            spacing: Theme.spacing

            Kirigami.FormLayout {
                Layout.fillWidth: true

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                    Kirigami.FormData.label: "Recording"
                }

                StateIndicator {
                    Kirigami.FormData.label: "State:"
                    kind: daemon.stateKind
                    text: daemon.stateText
                }

                Controls.Label {
                    Kirigami.FormData.label: "Buffered:"
                    visible: daemon.bufferedTime !== ""
                    text: daemon.bufferedTime
                }

                Controls.Label {
                    Kirigami.FormData.label: "Memory:"
                    visible: daemon.bufferedSize !== ""
                    text: daemon.bufferedSize
                }

                Controls.Button {
                    action: saveAction
                }

                Controls.Label {
                    Kirigami.FormData.label: "Last clip:"
                    visible: daemon.lastClip !== ""
                    text: daemon.lastClip
                    wrapMode: Text.WrapAnywhere
                }

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                    Kirigami.FormData.label: "Settings"
                }

                Controls.Label {
                    Kirigami.FormData.label: "Config file:"
                    text: daemon.configPath
                    wrapMode: Text.WrapAnywhere
                }

                Controls.Button {
                    text: "Open config file"
                    icon.name: "document-open"
                    enabled: daemon.configExists
                    onClicked: Qt.openUrlExternally(daemon.configUrl)
                }

                Controls.Label {
                    text: daemon.configExists
                        ? "Changes apply after the daemon restarts."
                        : "The file does not exist yet, so the defaults apply. Changes apply after the daemon restarts."
                    color: Theme.secondaryTextColor
                    wrapMode: Text.WordWrap
                }
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                type: Kirigami.MessageType.Error
                visible: daemon.errorText !== ""
                text: daemon.errorText
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                type: Kirigami.MessageType.Warning
                visible: daemon.lastFailure !== ""
                text: "Last save failed: " + daemon.lastFailure
            }
        }
    }
}
