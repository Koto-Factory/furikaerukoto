// Saving a clip by voice (#110, #122, ADRs 0024 and 0025): the switch, the
// phrases to choose from with their models, and looking for newer models.
// Nothing is downloaded and nothing listens unless the user asks for it here.
import QtQuick
import fyi.yoroi.Furikaerukoto

SettingsSection {
    id: section

    // `[wake_phrase] enabled`; like SwitchRow, this only reports clicks.
    property bool active: false
    property string error: ""
    // `[wake_phrase] model`: the ID of the chosen phrase.
    property string chosen: ""
    property string choiceError: ""
    // Whether the microphone is recorded; only what is recorded is heard.
    property bool microphone: false
    // The daemon's `WakePhrase` and `WakePhraseModel` (ID-version).
    property string listening: ""
    property string loaded: ""
    // Whether the page can be seen.
    property bool shown: false

    signal switched(bool on)
    signal picked(string id)

    property var rows: []
    readonly property var chosenRow: rows.find(row => row.phraseId === chosen) ?? null
    readonly property bool ready: chosenRow !== null && chosenRow.ready
    readonly property bool anyReady: rows.some(row => row.ready)
    // One of our models is here, so a newer one matters.
    readonly property bool oursHere: rows.some(row => row.ours && row.ready)

    readonly property string loadedId: loaded.slice(0, Math.max(0, loaded.lastIndexOf("-")))
    readonly property string loadedVersion: loaded.slice(loaded.lastIndexOf("-") + 1)

    function said(id) {
        return "“" + catalogue.words(id) + "”";
    }

    // What the switch does now, or why it does nothing.
    readonly property string status: {
        const phrase = section.said(section.chosen);
        const missing = "Not listening: " + phrase + " is not downloaded. Download it below, or choose another phrase.";
        if (!section.active)
            return section.ready
                ? "Say " + phrase + " while recording to save the whole replay, like the hotkey does."
                : section.anyReady
                    ? "Choose one of the downloaded phrases below first."
                    : "Say a phrase to save the whole replay. Download one below first.";
        switch (section.listening) {
        case "listening":
            // An older daemon that still runs after an update names none.
            if (section.loadedId !== "" && section.loadedId !== section.chosen)
                return "Listening for " + section.said(section.loadedId) + ". " + phrase
                    + " is used once recording restarts.";
            return "Listening. Say " + phrase + " to save the whole replay.";
        case "no_model":
            return section.ready
                ? "Not listening yet. Pause and resume recording to start."
                : missing;
        case "no_microphone":
            return section.microphone
                ? "Not listening: no microphone is being recorded."
                : "Not listening: the microphone is off, see above.";
        case "bluetooth":
            return "Not listening: your Bluetooth microphone is left out. Turn on “Bluetooth microphone” above to use it.";
        case "failed":
            return "Not listening: detection failed. Pause and resume recording to try again.";
        }
        return section.ready ? "Say " + phrase + " while recording to save the whole replay." : missing;
    }

    title: "wake phrase"

    // Once per window, and only for those who use our models.
    property bool looked: false
    function look() {
        if (!looked && shown && oursHere) {
            looked = true;
            catalogue.check();
        }
    }
    onShownChanged: look()
    onOursHereChanged: look()

    WakePhrases {
        id: catalogue
    }
    // The daemon looked too; a file may have been deleted by hand.
    onListeningChanged: rows.forEach(row => row.refresh())
    Connections {
        target: Qt.application
        function onAboutToQuit() {
            section.rows.forEach(row => row.cancel());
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

    Repeater {
        model: catalogue.ids

        WakePhraseRow {
            required property string modelData

            width: section.width
            phraseId: modelData
            phrases: catalogue
            chosen: section.chosen === modelData
            loaded: section.loadedId === modelData ? section.loadedVersion : ""
            error: chosen ? section.choiceError : ""
            onPicked: section.picked(modelData)
            onRemoveClicked: {
                // Without the model the switch would promise too much.
                if (chosen && section.active)
                    section.switched(false);
                if (!chosen || !section.active)
                    remove();
            }
        }
        onItemAdded: (index, item) => section.rows = section.rows.concat([item])
        onItemRemoved: (index, item) => section.rows = section.rows.filter(row => row !== item)
    }

    SettingRow {
        width: parent.width
        text: "Updates"
        note: catalogue.checking ? "Asking github.com for newer models…"
            : catalogue.asked ? "Checked: " + (section.rows.some(row => row.updatable)
                ? "a newer model is available above." : section.oursHere ? "your models are up to date." : "downloads get the newest version.")
            : "Models get better over time. When you use one of ours, this page asks github.com for newer ones. Everything runs on this computer; what your microphone hears never leaves it."
        error: catalogue.checking || catalogue.failure === "" ? "" : "Could not look for newer models: " + catalogue.failure

        ChoicePills {
            name: "Updates"
            actions: true
            enabled: !catalogue.checking
            options: [{ text: "check for updates", value: "check" }]
            onChosen: catalogue.check()
        }
    }
}
