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
    // The version the daemon is listening with; empty if with another phrase
    // or not at all.
    property string loaded: ""
    property string error: ""

    signal picked()
    signal removeClicked()

    readonly property string words: phrases.words(phraseId)
    // There and usable, also while an update runs or has failed.
    readonly property bool ready: model.version !== ""
    readonly property bool updatable: model.state === "update"
    readonly property bool inUse: loaded !== ""
    readonly property bool ours: phrases.ours(phraseId)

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
        if (ours && !phrases.asked) {
            waiting = true;
            phrases.check();
        } else {
            model.download();
        }
    }

    function megabytes(bytes) {
        return (bytes / 1e6).toFixed(1);
    }

    readonly property string note: {
        const size = megabytes(model.total) + " MB";
        if (waiting)
            return "Looking for the newest version…";
        switch (model.state) {
        case "running":
            return "Downloading version " + model.offered + ": " + megabytes(model.received) + " of " + size;
        case "missing":
            return "Not downloaded · " + size + " from " + (ours ? "our" : "LiveKit's") + " releases on github.com";
        case "update":
            return "Version " + model.version + " · version " + model.offered + " is available, " + size;
        }
        if (inUse && loaded !== model.version)
            return "Version " + model.version + " downloaded · used once recording restarts";
        return "Version " + model.version + " downloaded";
    }
    readonly property string problem: error !== "" ? error
        : model.failure === "" ? ""
        : model.state === "failed" ? "The download failed: " + model.failure
            + (ready ? ". Version " + model.version + " still works." : "")
        : model.failure
    // One word for the state, next to the phrase.
    readonly property string badge: inUse ? "listening"
        : model.state === "running" || waiting ? ""
        : model.state === "update" ? "update available"
        : ""

    implicitHeight: content.implicitHeight + 2 * Theme.sectionGap
    border.color: radio.visualFocus ? Theme.text
        : row.chosen ? Theme.accentSoft
        : radio.hovered && radio.enabled ? Theme.glassBorderStrong : Theme.glassBorder

    WakeModel {
        id: model
        phraseId: row.phraseId
        onStateChanged: {
            Qt.callLater(buttons.keepFocus);
            if (state === "running")
                row.Accessible.announce("Downloading the model for " + row.words);
            else if (state === "ready" && row.asked)
                row.Accessible.announce("The model for " + row.words + " is ready");
            else if (state === "failed")
                row.Accessible.announce("The download failed: " + failure);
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
                // Without its model it could not be heard.
                enabled: row.ready || row.chosen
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
                                text: row.badge === "" ? "" : "· " + row.badge
                                font.family: Theme.textFamily
                                font.pixelSize: Theme.sizeLabel
                                font.weight: Theme.weightHeavy
                                color: row.inUse ? Theme.micColor : Theme.text
                            }
                        }
                        Text {
                            id: noteText
                            width: parent.width
                            text: row.problem !== "" ? row.problem : row.note
                            wrapMode: Text.Wrap
                            font.family: Theme.textFamily
                            font.pixelSize: Theme.sizeBody
                            font.weight: Theme.weightMedium
                            color: row.problem !== "" ? Theme.danger : Theme.textMuted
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
                    options: {
                        if (row.waiting || model.state === "running")
                            return [{ text: "cancel", value: "cancel" }];
                        const all = [];
                        if (model.state === "missing")
                            all.push({ text: "download", value: "download" });
                        else if (model.state === "failed")
                            all.push({ text: "try again", value: "download" });
                        else if (model.state === "update")
                            all.push({ text: "update", value: "download" });
                        return row.ready ? all.concat([{ text: "remove", value: "remove" }]) : all;
                    }
                    onChosen: what => {
                        if (what === "download") {
                            row.download();
                        } else if (what === "cancel") {
                            row.cancel();
                        } else {
                            row.removeClicked();
                        }
                    }
                }
            }
        }

        Controls.ProgressBar {
            id: progress
            visible: model.state === "running"
            width: parent.width
            to: Math.max(1, model.total)
            value: model.received
            Accessible.name: "Downloading the model for " + row.words
            Accessible.description: row.note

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
