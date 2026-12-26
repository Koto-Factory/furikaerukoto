// One wake phrase (#122, ADR 0025): choosing it on the left, and its model
// with what is happening to it: not there, downloading, failed, there, or
// there with an update.
import QtQuick
import QtQuick.Controls.Basic as Controls
import fyi.yoroi.Furikaerukoto

GlassPanel {
    id: row

    required property string phraseId
    // The section's `WakePhrases`.
    required property WakePhrases phrases
    // What the config file says.
    property bool chosen: false
    // The daemon's `WakePhraseModel`, perhaps of another phrase.
    property string loaded: ""
    property string choiceError: ""

    signal picked()
    signal removeClicked()

    readonly property string words: phrases.words(phraseId)
    // There and usable, also while an update runs or has failed.
    readonly property bool ready: model.ready
    readonly property bool updatable: model.updatable

    // A download was started here: its end is news.
    property bool asked: false
    // It waits for the answer which model is the newest.
    property bool waiting: false

    function refresh() {
        model.refresh();
    }
    function cancel() {
        waiting = false;
        model.cancel();
    }
    function remove() {
        asked = false;
        model.remove();
    }
    function download() {
        asked = true;
        if (phrases.lookFirst(phraseId)) {
            waiting = true;
            phrases.check();
        } else {
            model.download();
        }
    }

    implicitHeight: content.implicitHeight + 2 * Theme.sectionGap
    border.color: radio.visualFocus ? Theme.text
        : row.chosen ? Theme.accentSoft
        : radio.hovered && radio.enabled ? Theme.glassBorderStrong : Theme.glassBorder

    WakeModel {
        id: model
        phraseId: row.phraseId
        waiting: row.waiting
        chosen: row.chosen
        choiceError: row.choiceError
        loaded: row.loaded
        onStateChanged: {
            Qt.callLater(buttons.keepFocus);
            const news = model.news(row.asked);
            if (news !== "")
                row.Accessible.announce(news);
        }
    }
    Connections {
        target: row.phrases
        function onFinished() {
            // What is newest may have changed.
            model.refresh();
            if (row.waiting) {
                row.waiting = false;
                // Also after a failed check: with the newest one known.
                model.download();
            }
        }
    }
    Component.onCompleted: model.refresh()

    Column {
        id: content
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.margins: Theme.sectionGap
        spacing: Theme.spacing

        Item {
            width: parent.width
            implicitHeight: Math.max(radio.implicitHeight, buttons.height)

            Controls.AbstractButton {
                id: radio
                anchors.left: parent.left
                anchors.right: buttons.left
                anchors.rightMargin: Theme.sectionGap
                anchors.verticalCenter: parent.verticalCenter
                enabled: model.usable
                activeFocusOnTab: true
                hoverEnabled: true
                onClicked: if (!row.chosen) row.picked()
                Accessible.role: Accessible.RadioButton
                Accessible.name: "Wake phrase: " + row.words
                Accessible.description: noteText.text
                Accessible.checkable: true
                Accessible.checked: row.chosen

                contentItem: Item {
                    implicitHeight: texts.implicitHeight

                    Rectangle {
                        id: circle
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.radioSize
                        height: Theme.radioSize
                        radius: height / 2
                        opacity: radio.enabled ? 1 : Theme.disabledOpacity
                        color: row.chosen ? Theme.accent : Theme.ink
                        border.width: Theme.borderWidth
                        border.color: row.chosen ? Theme.text : Theme.accentSoft

                        Rectangle {
                            anchors.centerIn: parent
                            visible: row.chosen
                            width: parent.width / 3
                            height: width
                            radius: height / 2
                            color: Theme.text
                        }
                    }

                    Column {
                        id: texts
                        anchors.left: circle.right
                        anchors.leftMargin: Theme.nowGap
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.tinySpacing

                        Row {
                            spacing: Theme.smallSpacing

                            Text {
                                id: wordsText
                                text: "“" + row.words + "”"
                                font.family: Theme.textFamily
                                font.pixelSize: Theme.sizeButton
                                font.weight: Theme.weightHeavy
                                color: Theme.text
                            }
                            Text {
                                anchors.baseline: wordsText.baseline
                                text: row.phrases.language(row.phraseId)
                                font.family: Theme.textFamily
                                font.pixelSize: Theme.sizeLabel
                                font.weight: Theme.weightMedium
                                color: Theme.textMuted
                            }
                            Text {
                                anchors.baseline: wordsText.baseline
                                visible: text !== ""
                                text: model.badge === "" ? "" : "· " + model.badge
                                font.family: Theme.textFamily
                                font.pixelSize: Theme.sizeLabel
                                font.weight: Theme.weightHeavy
                                color: model.inUse ? Theme.inUse : Theme.text
                            }
                        }
                        Text {
                            id: noteText
                            width: parent.width
                            text: model.problem !== "" ? model.problem : model.note
                            wrapMode: Text.Wrap
                            font.family: Theme.textFamily
                            font.pixelSize: Theme.sizeBody
                            font.weight: Theme.weightMedium
                            color: model.problem !== "" ? Theme.danger : Theme.textMuted
                        }
                    }
                }
            }

            // Other buttons take the place of the one pressed; the keyboard
            // stays with them.
            FocusScope {
                id: buttons

                function keepFocus() {
                    if (activeFocus)
                        pills.focusFirst();
                }

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                width: pills.width
                height: pills.height

                ChoicePills {
                    id: pills

                    name: "Model for " + row.words
                    actions: true
                    options: model.actions
                    onChosen: what => {
                        if (what === "download") {
                            row.download();
                        } else if (what === "cancel") {
                            row.cancel();
                        } else if (what === "remove") {
                            row.removeClicked();
                        }
                    }
                }
            }
        }

        Controls.ProgressBar {
            id: progress
            visible: model.running
            width: parent.width
            to: Math.max(1, model.total)
            value: model.received
            Accessible.name: "Downloading the model for " + row.words
            Accessible.description: model.note

            background: Rectangle {
                implicitHeight: Theme.progressHeight
                radius: height / 2
                color: Theme.ink
                border.width: Theme.borderWidth
                border.color: Theme.accentSoft
            }
            contentItem: Item {
                implicitHeight: Theme.progressHeight
                Rectangle {
                    // Never narrower than round.
                    width: Math.max(height, progress.visualPosition * parent.width)
                    height: parent.height
                    radius: height / 2
                    color: Theme.accent
                    border.width: Theme.borderWidth
                    border.color: Theme.text
                }
            }
        }
    }
}
