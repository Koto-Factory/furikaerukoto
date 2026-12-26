// The settings tab: what starts and stops furikaerukoto (#84, ADR 0014) and
// what is in config.toml (#96, ADR 0019). Every control shows what the file
// says and writes a change at once.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Dialogs
import fyi.yoroi.Furikaerukoto

Item {
    id: page

    signal quitClicked()

    // False until a valid file was read once: there is nothing to show yet.
    readonly property bool known: settings.seconds > 0

    // The CPU encodes: always H.264 (ADR 0023).
    readonly property bool software: settings.encoder === "software"

    // The reason the last change of `key` was refused.
    function errorOf(key) {
        return settings.failedKey === key ? settings.failure : "";
    }

    // Scrolls until the setting `item` belongs to can be seen, with its note.
    function reveal(item) {
        let row = null;
        for (let up = item; up !== column; up = up.parent) {
            if (!up)
                return;
            // Settings are what the column and its sections hold.
            if (!row && (up.parent === column || up.parent?.parent === column))
                row = up;
        }
        if (!row)
            return;
        const top = row.mapToItem(column, 0, 0).y;
        const bottom = top + row.height + 2 * Theme.pagePadding;
        const y = Math.max(Math.min(scroll.contentY, top), bottom - scroll.height);
        scroll.contentY = Math.max(0, Math.min(y, scroll.contentHeight - scroll.height));
    }
    function revealFocused() {
        const item = page.Window.activeFocusItem;
        if (item)
            page.reveal(item);
    }

    Autostart {
        id: autostart
    }
    Settings {
        id: settings
    }
    DaemonStatus {
        id: daemon
        onStateKindChanged: settings.daemonState(stateKind)
    }

    Component.onCompleted: {
        autostart.refresh();
        settings.refresh();
        settings.daemonState(daemon.stateKind);
    }

    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: revealFocused()

    FolderDialog {
        id: folderDialog
        title: "Where clips are saved"
        onAccepted: {
            const path = decodeURIComponent(selectedFolder.toString().replace(/^file:\/\//, ""));
            settings.setText("clips.directory", path);
        }
    }

    Flickable {
        id: scroll
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: offer.visible ? offer.top : parent.bottom
        anchors.bottomMargin: offer.visible ? Theme.spacing : 0
        contentHeight: column.height + 2 * Theme.pagePadding
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        // The banner below takes room when it appears.
        onHeightChanged: page.revealFocused()
        Controls.ScrollBar.vertical: Controls.ScrollBar {}

        Column {
            id: column
            y: Theme.pagePadding
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(Theme.settingsWidth, page.width - 2 * Theme.pagePadding)
            spacing: Theme.columnGap

            Text {
                text: "settings"
                font.family: Theme.displayFamily
                font.pixelSize: Theme.sizeHeading
                color: Theme.text
            }

            SettingsBanner {
                width: parent.width
                visible: settings.fileError !== ""
                bad: true
                text: "The settings file cannot be used"
                note: settings.fileError + "\nNothing here changes it until that is fixed."
                action: "open file"
                onTriggered: Qt.openUrlExternally(daemon.configUrl)
            }

            SwitchRow {
                width: parent.width
                text: "Start with the desktop"
                note: "Starts in the tray, without this window, and records right away."
                active: autostart.enabled
                error: autostart.error
                onSwitched: on => autostart.turn(on)
            }

            SettingsSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                title: "appearance"

                SettingRow {
                    width: parent.width
                    text: "Colours"
                    note: "For the window, the save popup and the app icon. Changes at once."
                    error: page.errorOf("appearance.color_scheme")
                    ChoicePills {
                        name: "Colours"
                        options: [{ text: "indigo", value: "indigo" }, { text: "mono", value: "mono" }, { text: "forest", value: "forest" }]
                        value: settings.colorScheme
                        onChosen: scheme => settings.setText("appearance.color_scheme", scheme)
                    }
                }
                SwitchRow {
                    width: parent.width
                    text: "Background pattern"
                    note: "Each set of colours has its own."
                    active: settings.backgroundPattern
                    error: page.errorOf("appearance.background_pattern")
                    onSwitched: on => settings.setSwitch("appearance.background_pattern", on)
                }
            }

            Text {
                width: parent.width
                visible: page.known
                text: "The settings below apply when recording next starts. The save popup changes at once."
                wrapMode: Text.Wrap
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeBody
                font.weight: Theme.weightMedium
                color: Theme.textMuted
            }

            SettingsSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                title: "replay"

                SettingRow {
                    width: parent.width
                    text: "Length"
                    note: "How far back a clip goes."
                    error: page.errorOf("buffer.seconds")
                    NumberField {
                        name: "Length"
                        value: settings.seconds
                        unit: "seconds"
                        error: page.errorOf("buffer.seconds")
                        onEntered: n => settings.setNumber("buffer.seconds", n)
                    }
                }
                SettingRow {
                    width: parent.width
                    text: "Memory limit"
                    note: settings.memoryCap === 0
                        ? "Up to " + settings.automaticCap + " MB, from length and bitrate."
                        : "The replay gets shorter if it does not fit. Automatic would be "
                            + settings.automaticCap + " MB."
                    error: page.errorOf("buffer.memory_cap_mb")
                    NumberField {
                        visible: settings.memoryCap !== 0
                        name: "Memory limit"
                        value: settings.memoryCap
                        unit: "MB"
                        error: page.errorOf("buffer.memory_cap_mb")
                        onEntered: n => settings.setNumber("buffer.memory_cap_mb", n)
                    }
                    ChoicePills {
                        name: "Memory limit"
                        options: [{ text: "automatic", value: true }, { text: "fixed", value: false }]
                        value: settings.memoryCap === 0
                        onChosen: automatic => automatic
                            ? settings.unset("buffer.memory_cap_mb")
                            : settings.setNumber("buffer.memory_cap_mb", settings.automaticCap)
                    }
                }
            }

            SettingsSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                title: "video"

                SettingRow {
                    width: parent.width
                    text: "Encoder"
                    note: "The GPU hardly slows games down. The CPU is for GPUs without a video encoder: it keeps about one and a half cores busy at 1080p and 60 fps, all the time while recording."
                    error: page.errorOf("video.encoder")
                    ChoicePills {
                        name: "Encoder"
                        options: [{ text: "GPU", value: "gpu" }, { text: "CPU", value: "software" }]
                        value: settings.encoder
                        onChosen: encoder => settings.setText("video.encoder", encoder)
                    }
                }
                SettingRow {
                    width: parent.width
                    text: "Codec"
                    note: page.software
                        ? "The CPU always encodes H.264."
                        : "HEVC looks better at the same size; H.264 plays everywhere."
                    error: page.errorOf("video.codec")
                    ChoicePills {
                        name: "Codec"
                        options: page.software
                            ? [{ text: "H.264", value: "h264" }]
                            : [{ text: "HEVC", value: "hevc" }, { text: "H.264", value: "h264" }]
                        value: page.software ? "h264" : settings.codec
                        onChosen: codec => settings.setText("video.codec", codec)
                    }
                }
                SettingRow {
                    width: parent.width
                    text: "Resolution"
                    note: page.software ? "With the CPU, 1080p at most is recommended." : ""
                    error: page.errorOf("video.resolution")
                    ChoicePills {
                        // Another size from the file gets a pill of its own.
                        readonly property var usual: [
                            { text: "screen", value: "native" },
                            { text: "1440p", value: "2560x1440" },
                            { text: "1080p", value: "1920x1080" },
                            { text: "720p", value: "1280x720" }
                        ]
                        name: "Resolution"
                        options: settings.resolution === "" || usual.some(o => o.value === settings.resolution)
                            ? usual
                            : usual.concat([{ text: settings.resolution, value: settings.resolution }])
                        value: settings.resolution
                        onChosen: size => settings.setText("video.resolution", size)
                    }
                }
                SettingRow {
                    width: parent.width
                    text: "Frame rate"
                    error: page.errorOf("video.framerate")
                    NumberField {
                        name: "Frame rate"
                        value: settings.framerate
                        unit: "fps"
                        error: page.errorOf("video.framerate")
                        onEntered: n => settings.setNumber("video.framerate", n)
                    }
                }
                SettingRow {
                    width: parent.width
                    text: "Bitrate"
                    note: "Higher looks better and needs more memory and disk space."
                    error: page.errorOf("video.bitrate_kbps")
                    NumberField {
                        name: "Bitrate"
                        value: settings.bitrate
                        unit: "kbit/s"
                        error: page.errorOf("video.bitrate_kbps")
                        onEntered: n => settings.setNumber("video.bitrate_kbps", n)
                    }
                }
            }

            SettingsSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                title: "audio"

                SwitchRow {
                    width: parent.width
                    text: "System audio"
                    note: "What you hear: the game, voice chat, music."
                    active: settings.systemAudio
                    error: page.errorOf("audio.system")
                    onSwitched: on => settings.setSwitch("audio.system", on)
                }
                SwitchRow {
                    width: parent.width
                    text: "Microphone"
                    note: "Your default input, on its own track."
                    active: settings.microphone
                    error: page.errorOf("audio.microphone")
                    onSwitched: on => settings.setSwitch("audio.microphone", on)
                }
                SwitchRow {
                    width: parent.width
                    // Changes nothing while the microphone is off (ADR 0021).
                    enabled: settings.microphone
                    text: "Bluetooth microphone"
                    note: "Also records a Bluetooth headset's microphone, which lowers the headset's sound quality. If this is off, clips leave out your voice while you use one."
                    active: settings.bluetoothMicrophone
                    error: page.errorOf("audio.bluetooth_microphone")
                    onSwitched: on => settings.setSwitch("audio.bluetooth_microphone", on)
                }
            }

            WakePhraseSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                active: settings.wakePhrase
                microphone: settings.microphone
                chosen: settings.wakePhraseModel
                listening: daemon.wakePhrase
                loaded: daemon.wakePhraseModel
                error: page.errorOf("wake_phrase.enabled")
                choiceError: page.errorOf("wake_phrase.model")
                shown: page.visible
                onPicked: id => settings.setText("wake_phrase.model", id)
                onSwitched: on => settings.setSwitch("wake_phrase.enabled", on)
            }

            SettingsSection {
                width: parent.width
                visible: page.known
                enabled: settings.fileError === ""
                title: "clips"

                SettingRow {
                    width: parent.width
                    text: "Folder"
                    note: settings.clipDir
                    error: page.errorOf("clips.directory")
                    ChoicePills {
                        name: "Folder"
                        actions: true
                        options: [{ text: "choose…", value: "choose" }]
                        onChosen: folderDialog.open()
                    }
                    ChoicePills {
                        visible: !settings.defaultClipDir
                        actions: true
                        name: "Folder"
                        options: [{ text: "use default", value: "default" }]
                        onChosen: settings.unset("clips.directory")
                    }
                }
                SwitchRow {
                    width: parent.width
                    text: "Save popup"
                    note: "Shows each saved clip over the game."
                    active: settings.popup
                    error: page.errorOf("popup.enabled")
                    onSwitched: on => settings.setSwitch("popup.enabled", on)
                }
                SwitchRow {
                    width: parent.width
                    text: "Notifications"
                    note: "When recording stops by itself, and for saves the popup cannot show."
                    active: settings.notifications
                    error: page.errorOf("notifications.enabled")
                    onSwitched: on => settings.setSwitch("notifications.enabled", on)
                }
            }

            PillButton {
                text: "quit furikaerukoto"
                leftPadding: Theme.panelPadding
                rightPadding: Theme.panelPadding
                fill: Theme.ink
                onClicked: page.quitClicked()
            }
        }
    }

    // Stays in sight wherever the page is scrolled to.
    SettingsBanner {
        id: offer
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.sectionGap
        anchors.horizontalCenter: parent.horizontalCenter
        width: column.width
        visible: settings.offer !== "" || settings.restarting
        bad: settings.restartError !== ""
        text: bad ? settings.restartError
            : settings.offer === "start" ? "Recording has stopped"
            : "Recording still uses the old settings"
        note: settings.offer === "start"
            ? "Start it again with the new settings."
            : "Restarting clears the replay buffer. Save a clip first if you need it."
        action: settings.offer === "start" ? "start recording" : "restart recording"
        actionEnabled: !settings.restarting
        onTriggered: settings.restart()
    }
}
