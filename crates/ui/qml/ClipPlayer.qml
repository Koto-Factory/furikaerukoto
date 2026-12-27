// Plays one clip in a popup over the dimmed page, or over the whole window
// in full screen (ADR 0027). The window creates it per clip; destroying it
// ends playback.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Layouts
import QtMultimedia

FocusScope {
    id: root

    // The clip, as ClipLibrary describes it.
    property var entry: null
    property bool fullScreen: false

    readonly property bool playing: player.playbackState === MediaPlayer.PlayingState
    readonly property bool failed: player.error !== MediaPlayer.NoError
    readonly property alias position: player.position
    readonly property alias duration: player.duration

    // The audio track heard. MediaPlayer.activeAudioTrack changes without
    // telling (Qt 6.12), so bindings cannot use it.
    property int track: 0

    // Full screen hides the bars while the pointer rests and the clip plays.
    property bool pointerRests: false
    readonly property bool barsShown: !fullScreen || !pointerRests || !playing || failed
        || seekBar.visualFocus || volumeBar.visualFocus || trackRow.activeFocus

    signal closeRequested()
    signal fullScreenRequested(bool on)
    signal externalRequested(string path)

    function start() {
        player.source = localUrl(entry.path);
        player.play();
    }

    // `path` as a file URL; names may hold "#", "?" and "%".
    function localUrl(path) {
        return "file://" + path.split("/").map(encodeURIComponent).join("/");
    }

    function togglePlaying() {
        if (playing)
            player.pause();
        else
            player.play();
    }

    function seek(ms) {
        // A clip that ended is stopped, and only shows a new position once
        // it is loaded again.
        if (player.playbackState === MediaPlayer.StoppedState)
            player.pause();
        player.position = Math.max(0, Math.min(player.duration, ms));
    }

    function openExternal() {
        player.pause();
        externalRequested(entry.path);
    }

    function leave() {
        if (fullScreen)
            fullScreenRequested(false);
        else
            closeRequested();
    }

    function clock(ms) {
        const s = Math.floor(ms / 1000);
        const two = n => String(n).padStart(2, "0");
        return s >= 3600
            ? Math.floor(s / 3600) + ":" + two(Math.floor(s / 60) % 60) + ":" + two(s % 60)
            : Math.floor(s / 60) + ":" + two(s % 60);
    }

    function pointerMoved() {
        pointerRests = false;
        restTimer.restart();
    }

    onFullScreenChanged: pointerMoved()

    Keys.onPressed: event => {
        event.accepted = true;
        switch (event.key) {
        case Qt.Key_Space:
            if (!event.isAutoRepeat)
                togglePlaying();
            break;
        case Qt.Key_Left:
            seek(player.position - Theme.playerSkip);
            break;
        case Qt.Key_Right:
            seek(player.position + Theme.playerSkip);
            break;
        case Qt.Key_F:
            if (!event.isAutoRepeat)
                fullScreenRequested(!fullScreen);
            break;
        case Qt.Key_Escape:
            if (!event.isAutoRepeat)
                leave();
            break;
        default:
            event.accepted = false;
        }
    }

    Accessible.role: Accessible.Dialog
    Accessible.name: entry ? "playing " + entry.name : ""

    Timer {
        id: restTimer
        interval: Theme.playerHideDelay
        onTriggered: root.pointerRests = true
    }

    MediaPlayer {
        id: player
        videoOutput: video
        audioOutput: AudioOutput {
            muted: volumeBar.muted
            // The ear hears loudness roughly logarithmically.
            volume: volumeBar.value * volumeBar.value
        }
        onErrorOccurred: (error, text) =>
            console.warn("furikaerukoto-ui: cannot play " + root.entry.path + ": " + text)
    }

    component Bar: Controls.Slider {
        id: slider
        focusPolicy: Qt.TabFocus
        implicitHeight: Theme.playerButtonSize
        padding: 0
        background: Rectangle {
            x: 0
            y: (slider.height - height) / 2
            width: slider.width
            height: Theme.sliderTrack
            radius: height / 2
            color: Theme.glassBorderStrong
            Rectangle {
                width: slider.handle.x + slider.handle.width / 2
                height: parent.height
                radius: height / 2
                color: Theme.text
            }
        }
        handle: Rectangle {
            x: slider.visualPosition * (slider.width - width)
            y: (slider.height - height) / 2
            width: Theme.sliderKnob
            height: width
            radius: width / 2
            color: Theme.text
            border.width: slider.visualFocus ? Theme.borderWidth : 0
            border.color: Theme.accentSoft
        }
    }

    // The dimmed page; a click on it closes the player.
    Rectangle {
        anchors.fill: parent
        color: root.fullScreen ? Theme.picture : Theme.scrim
        MouseArea {
            anchors.fill: parent
            onClicked: root.closeRequested()
        }
    }

    Rectangle {
        id: panel

        // The largest that shows the whole picture between the bars.
        readonly property real aspect: video.sourceRect.height > 0
            ? video.sourceRect.width / video.sourceRect.height
            : Theme.thumbWidth / Theme.thumbHeight
        readonly property real room: root.height - 2 * Theme.playerMargin - 2 * Theme.playerBarHeight
        readonly property real fittingWidth: Math.max(Theme.nowTextWidth,
            Math.min(root.width - 2 * Theme.pagePadding, room * aspect))

        anchors.centerIn: parent
        width: root.fullScreen ? root.width : fittingWidth
        height: root.fullScreen ? root.height
            : Math.min(room, width / aspect) + 2 * Theme.playerBarHeight
        radius: root.fullScreen ? 0 : Theme.radiusCard
        color: root.fullScreen ? Theme.picture : Theme.panel
        border.width: root.fullScreen ? 0 : Theme.hairline
        border.color: Theme.glassBorderStrong

        Rectangle {
            anchors.fill: parent
            anchors.topMargin: root.fullScreen ? 0 : Theme.playerBarHeight
            anchors.bottomMargin: anchors.topMargin
            color: Theme.picture

            // Until the first frame, and at the end where Qt (before 6.9)
            // cannot keep the last one.
            Image {
                anchors.fill: parent
                source: root.entry ? root.entry.thumbnail : ""
                fillMode: Image.PreserveAspectFit
                visible: !root.failed
            }
            VideoOutput {
                id: video
                anchors.fill: parent
                Component.onCompleted: {
                    if ("endOfStreamPolicy" in video)
                        video.endOfStreamPolicy = VideoOutput.KeepLastFrame;
                }
            }
            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: root.barsShown ? Qt.ArrowCursor : Qt.BlankCursor
                onPositionChanged: root.pointerMoved()
                onClicked: if (!root.failed) root.togglePlaying()
                onDoubleClicked: {
                    // Takes back what the first click did.
                    if (!root.failed)
                        root.togglePlaying();
                    root.fullScreenRequested(!root.fullScreen);
                }
            }

            Column {
                anchors.centerIn: parent
                width: parent.width - 2 * Theme.pagePadding
                spacing: Theme.spacing
                visible: root.failed
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: "this clip can't be played here"
                    font.family: Theme.displayFamily
                    font.pixelSize: Theme.sizeSubheading
                    color: Theme.text
                }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    text: player.errorString
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeBody
                    font.weight: Theme.weightBold
                    color: Theme.danger
                    Accessible.role: Accessible.AlertMessage
                    Accessible.name: text
                }
            }
        }

        // Name, default player, close.
        Rectangle {
            id: topBar
            width: parent.width
            height: Theme.playerBarHeight
            color: root.fullScreen ? Theme.playerBar : "transparent"
            opacity: root.barsShown ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.normal } }

            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                onPositionChanged: root.pointerMoved()
            }
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.sectionGap
                anchors.rightMargin: Theme.spacing
                spacing: Theme.smallSpacing

                Text {
                    Layout.fillWidth: true
                    text: root.entry ? root.entry.name : ""
                    elide: Text.ElideRight
                    font.family: Theme.displayFamily
                    font.pixelSize: Theme.sizeBrand
                    color: root.entry && root.entry.named ? Theme.text : Theme.textMuted
                }
                PillButton {
                    id: externalButton
                    objectName: "external"
                    Layout.preferredWidth: externalMetrics.width + 2 * Theme.sectionGap
                    Layout.preferredHeight: Theme.playerPillHeight
                    text: "open in default player"
                    textSize: Theme.sizeLabel
                    fill: root.failed ? Theme.accent : Theme.ink
                    focusPolicy: Qt.TabFocus
                    onClicked: root.openExternal()
                    TextMetrics {
                        id: externalMetrics
                        text: externalButton.text
                        font: externalButton.contentItem.font
                    }
                }
                PlayerButton {
                    objectName: "close"
                    kind: "close"
                    text: "close"
                    onClicked: root.closeRequested()
                }
            }
        }

        // Playback controls.
        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: Theme.playerBarHeight
            color: root.fullScreen ? Theme.playerBar : "transparent"
            opacity: topBar.opacity

            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                onPositionChanged: root.pointerMoved()
            }
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spacing
                anchors.rightMargin: Theme.spacing
                spacing: Theme.smallSpacing
                enabled: !root.failed

                PlayerButton {
                    objectName: "play"
                    kind: root.playing ? "pause" : "play"
                    text: kind
                    onClicked: root.togglePlaying()
                }
                Text {
                    text: root.clock(seekBar.pressed ? seekBar.value : player.position)
                        + " / " + root.clock(player.duration)
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeLabel
                    font.weight: Theme.weightBold
                    font.features: { "tnum": 1 }
                    color: Theme.text
                }
                Bar {
                    id: seekBar
                    objectName: "seek"

                    // Dragging holds the picture still at the new place.
                    property bool resumeAfter: false

                    Layout.fillWidth: true
                    Layout.leftMargin: Theme.tinySpacing
                    Layout.rightMargin: Theme.tinySpacing
                    to: Math.max(1, player.duration)
                    stepSize: Theme.playerSkip
                    enabled: player.seekable
                    Accessible.name: "position"

                    onPressedChanged: {
                        if (pressed) {
                            resumeAfter = root.playing;
                            player.pause();
                        } else {
                            scrubTimer.stop();
                            root.seek(value);
                            if (resumeAfter)
                                player.play();
                        }
                    }
                    onMoved: {
                        if (!pressed)
                            root.seek(value);
                        else if (!scrubTimer.running)
                            scrubTimer.start();
                    }

                    Binding {
                        target: seekBar
                        property: "value"
                        value: player.position
                        when: !seekBar.pressed
                        restoreMode: Binding.RestoreNone
                    }
                    // Each seek decodes from a keyframe: not one per pixel.
                    Timer {
                        id: scrubTimer
                        interval: Theme.playerScrubInterval
                        onTriggered: root.seek(seekBar.value)
                    }
                }

                // One audio track plays at a time.
                Row {
                    id: trackRow
                    spacing: Theme.tinySpacing
                    visible: player.audioTracks.length > 1
                    Repeater {
                        model: trackRow.visible ? player.audioTracks.length : 0
                        PillButton {
                            id: trackButton
                            required property int index
                            readonly property bool current: index === root.track
                            objectName: "track" + index
                            width: trackMetrics.width + 2 * Theme.sectionGap
                            height: Theme.playerPillHeight
                            // The player may find more tracks than the library did.
                            text: root.entry.tracks[index] ?? "track " + (index + 1)
                            textSize: Theme.sizeLabel
                            fill: current ? Theme.accent : Theme.ink
                            focusPolicy: Qt.TabFocus
                            Accessible.role: Accessible.RadioButton
                            Accessible.name: "sound: " + text
                            Accessible.checkable: true
                            Accessible.checked: current
                            onClicked: {
                                player.activeAudioTrack = index;
                                root.track = index;
                            }
                            TextMetrics {
                                id: trackMetrics
                                text: trackButton.text
                                font: trackButton.contentItem.font
                            }
                        }
                    }
                }

                PlayerButton {
                    objectName: "mute"
                    kind: volumeBar.muted || volumeBar.value === 0 ? "muted" : "sound"
                    text: volumeBar.muted ? "unmute" : "mute"
                    onClicked: volumeBar.muted = !volumeBar.muted
                }
                Bar {
                    id: volumeBar
                    objectName: "volume"
                    property bool muted: false
                    Layout.preferredWidth: Theme.playerVolumeWidth
                    value: 1
                    stepSize: 0.1
                    Accessible.name: "volume"
                    onMoved: muted = false
                }
                PlayerButton {
                    objectName: "fullscreen"
                    kind: root.fullScreen ? "windowed" : "fullscreen"
                    text: root.fullScreen ? "leave full screen" : "full screen"
                    onClicked: root.fullScreenRequested(!root.fullScreen)
                }
            }
        }
    }
}
