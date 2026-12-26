// Saving a clip by voice (#110, #122, ADRs 0024 and 0025): the switch, the
// phrases to choose from with their models, and looking for newer models.
// Nothing is downloaded and nothing listens unless the user asks for it here.
// All texts and decisions come from WakePhrases and WakeModel.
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
    function idsOf(rows) {
        return rows.map(row => row.phraseId);
    }

    title: "wake phrase"

    // Once per window, and only for those who use our models.
    property bool looked: false
    function look() {
        if (!looked && shown && catalogue.oursHere) {
            looked = true;
            catalogue.check();
        }
    }
    onShownChanged: look()

    WakePhrases {
        id: catalogue
        enabled: section.active
        chosen: section.chosen
        microphone: section.microphone
        listening: section.listening
        loaded: section.loaded
        ready: section.idsOf(section.rows.filter(row => row.ready))
        updatable: section.idsOf(section.rows.filter(row => row.updatable))
        onOursHereChanged: section.look()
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
        enabled: catalogue.usable
        text: "Save by voice"
        note: catalogue.status
        active: section.active
        error: section.error
        onSwitched: on => {
            if (!on || catalogue.canTurnOn)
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
            loaded: section.loaded
            choiceError: section.choiceError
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
        note: catalogue.updatesNote
        error: catalogue.updatesError

        ChoicePills {
            name: "Updates"
            actions: true
            enabled: !catalogue.checking
            options: [{ text: "check for updates", value: "check" }]
            onChosen: catalogue.check()
        }
    }
}
