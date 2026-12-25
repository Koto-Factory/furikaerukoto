// Saving a clip by voice (#110, ADR 0024): the switch, and the detection
// model, which has to be downloaded first. Nothing is downloaded and nothing
// listens unless the user asks for it here.
import QtQuick
import QtQuick.Controls.Basic as Controls
import fyi.yoroi.Furikaerukoto

SettingsSection {
    id: section

    // `[wake_phrase] enabled`; like SwitchRow, this only reports clicks.
    property bool active: false
    property string error: ""
    // Whether the microphone is recorded; only what is recorded is heard.
    property bool microphone: false
    // The daemon's `WakePhrase`.
    property string listening: ""

    signal switched(bool on)

    readonly property bool ready: model.state === "ready"
    readonly property string said: "“" + model.phrase + "”"

    function megabytes(bytes) {
        return (bytes / 1e6).toFixed(1);
    }

    // What the switch does now, or why it does nothing.
    readonly property string status: {
        if (!section.active)
            return section.ready
                ? "Say " + section.said + " while recording to save the whole replay, like the hotkey does."
                : "Say " + section.said + " to save the whole replay. Download the detection model below first.";
        switch (section.listening) {
        case "listening":
            return "Listening. Say " + section.said + " to save the whole replay.";
        case "no_model":
            return section.ready
                ? "Not listening yet. Pause and resume recording to start."
                : "Not listening: the detection model is missing. Download it below.";
        case "no_microphone":
            return section.microphone
                ? "Not listening: no microphone is being recorded."
                : "Not listening: the microphone is off, see above.";
        case "bluetooth":
            return "Not listening: your Bluetooth microphone is left out. Turn on “Bluetooth microphone” above to use it.";
        case "failed":
            return "Not listening: detection failed. Pause and resume recording to try again.";
        }
        return "Say " + section.said + " while recording to save the whole replay.";
    }

    title: "wake phrase"

    WakeModel {
        id: model
        onStateChanged: {
            Qt.callLater(modelButtons.keepFocus);
            if (state === "running")
                modelRow.Accessible.announce("Downloading the detection model");
            else if (state === "ready" && modelRow.asked)
                modelRow.Accessible.announce("The detection model is ready");
            else if (state === "failed")
                modelRow.Accessible.announce("The download failed: " + failure);
        }
    }
    // The daemon looked too; the file may have been deleted by hand.
    onListeningChanged: model.refresh()
    Component.onCompleted: model.refresh()
    Connections {
        target: Qt.application
        function onAboutToQuit() {
            model.cancel();
        }
    }

    SwitchRow {
        width: parent.width
        // Can always be turned off, also without the model.
        enabled: section.ready || section.active
        text: "Save by voice"
        note: section.status
        active: section.active
        error: section.error
        onSwitched: on => {
            if (!on || section.ready)
                section.switched(on);
        }
    }

    SettingRow {
        id: modelRow

        // A download was started here, so its end is news.
        property bool asked: false

        width: parent.width
        text: "Detection model"
        note: model.state === "running"
            ? section.megabytes(model.received) + " of " + section.megabytes(model.total) + " MB"
            : section.ready
                ? "Downloaded, " + section.megabytes(model.total) + " MB. It runs on this computer; what your microphone hears never leaves it."
                : "Needed to recognise " + section.said + ": " + section.megabytes(model.total)
                    + " MB from LiveKit on github.com. It runs on this computer; what your microphone hears never leaves it."
        error: model.failure === "" ? ""
            : model.state === "failed" ? "The download failed: " + model.failure : model.failure

        Controls.ProgressBar {
            id: progress
            anchors.verticalCenter: parent.verticalCenter
            visible: model.state === "running"
            width: Theme.progressWidth
            to: model.total
            value: model.received
            Accessible.name: "Downloading the detection model"
            Accessible.description: modelRow.note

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

        // Another button takes the place of the one pressed; the keyboard
        // stays with them.
        FocusScope {
            id: modelButtons

            function keepFocus() {
                if (!activeFocus)
                    return;
                for (const pills of buttons.children) {
                    if (pills.visible)
                        pills.focusFirst();
                }
            }

            width: buttons.width
            height: buttons.height

            Row {
                id: buttons

                ChoicePills {
                    visible: model.state === "missing" || model.state === "failed"
                    name: "Detection model"
                    actions: true
                    options: [{ text: model.state === "failed" ? "try again" : "download", value: "download" }]
                    onChosen: {
                        modelRow.asked = true;
                        model.download();
                    }
                }
                ChoicePills {
                    visible: model.state === "running"
                    name: "Detection model"
                    actions: true
                    options: [{ text: "cancel", value: "cancel" }]
                    onChosen: model.cancel()
                }
                ChoicePills {
                    visible: section.ready
                    name: "Detection model"
                    actions: true
                    options: [{ text: "remove", value: "remove" }]
                    onChosen: {
                        // Without the model the switch would promise too much.
                        if (section.active)
                            section.switched(false);
                        if (!section.active)
                            model.remove();
                    }
                }
            }
        }
    }
}
