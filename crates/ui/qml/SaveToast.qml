// The save popup (#68): "saved!" with length, size and folder, or "not
// saved" with the reason. A bar along the bottom counts down until it hides;
// hovering pauses it. Texts come from a SaveNotice. SaveOverlay puts it on
// the desktop.
import QtQuick
import QtQuick.Effects
import fyi.yoroi.Furikaerukoto

Item {
    id: toast

    required property SaveNotice notice
    property int seconds: Theme.toastSeconds
    readonly property bool shown: state === "shown"
    // From arrival until the fade-out has finished.
    property bool active: false
    // What lies behind is blurred; if not, the card is more opaque, so its
    // text stays readable (ADR 0026).
    property bool blurred: false
    // Off for --screenshot: Qt's software renderer, used by the offscreen
    // platform, draws no effects, so a masked card would come out empty.
    property bool masked: true

    // The popup has faded out.
    signal dismissed()

    implicitWidth: Theme.toastWidth
    implicitHeight: Theme.toastHeight
    opacity: 0
    visible: opacity > 0

    Connections {
        target: toast.notice
        function onArrived() {
            toast.show();
        }
    }

    // Shows the notice's current texts and restarts the countdown.
    function show() {
        toast.active = true;
        toast.state = "shown";
        countdown.restart();
    }

    states: State {
        name: "shown"
        PropertyChanges { toast.opacity: 1; toast.scale: 1 }
    }
    transitions: [
        Transition {
            to: "shown"
            NumberAnimation { properties: "opacity,scale"; duration: Theme.normal; easing.type: Easing.OutBack }
        },
        Transition {
            from: "shown"
            SequentialAnimation {
                NumberAnimation { properties: "opacity,scale"; duration: Theme.normal; easing.type: Easing.InCubic }
                ScriptAction {
                    script: {
                        toast.active = false;
                        toast.dismissed();
                    }
                }
            }
        }
    ]
    // Pops in from slightly smaller; it stays inside its overlay surface.
    scale: Theme.toastStartScale

    NumberAnimation {
        id: countdown
        target: bar
        property: "progress"
        from: 1
        to: 0
        duration: toast.seconds * 1000
        paused: running && hover.hovered
        onFinished: toast.state = ""
    }

    HoverHandler { id: hover }

    // The card is drawn through this rounded mask, so the countdown bar
    // follows the corners.
    Item {
        id: cardMask
        anchors.fill: parent
        visible: false
        layer.enabled: true
        Rectangle { anchors.fill: parent; radius: Theme.radiusPanel; color: "black" }
    }

    Rectangle {
        id: card
        anchors.fill: parent
        radius: Theme.radiusPanel
        color: toast.blurred ? Theme.panelGlass : Theme.panelNearSolid
        border.width: Theme.hairline
        border.color: Theme.glassBorderStrong
        layer.enabled: toast.masked
        layer.effect: MultiEffect {
            maskEnabled: true
            maskSource: cardMask
            maskThresholdMin: 0.5
            maskSpreadAtMin: 1.0
        }

        Row {
            anchors.fill: parent
            anchors.margins: Theme.toastPadding
            spacing: Theme.toastPadding

            Item {
                width: Theme.toastThumbWidth
                height: Theme.toastThumbHeight
                anchors.verticalCenter: parent.verticalCenter

                Thumbnail {
                    anchors.fill: parent
                    seed: toast.notice.detail
                    visible: !toast.notice.failed
                }
                PlayBadge {
                    anchors.centerIn: parent
                    width: Theme.playBadgeSize * 0.75
                    height: width
                    visible: !toast.notice.failed
                }
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusThumb
                    color: Theme.ink
                    border.width: Theme.borderWidth
                    border.color: Theme.danger
                    visible: toast.notice.failed
                    Text {
                        anchors.centerIn: parent
                        text: "!"
                        font.family: Theme.displayFamily
                        font.pixelSize: Theme.sizeHeading * 1.5
                        color: Theme.danger
                    }
                }
            }

            Column {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - Theme.toastThumbWidth - Theme.toastPadding
                spacing: Theme.tinySpacing

                Text {
                    text: toast.notice.title
                    font.family: Theme.displayFamily
                    font.pixelSize: Theme.toastTitleSize
                    color: toast.notice.failed ? Theme.danger : Theme.accentSoft
                }
                Text {
                    width: parent.width
                    text: toast.notice.detail
                    elide: Text.ElideRight
                    maximumLineCount: toast.notice.failed ? 2 : 1
                    wrapMode: toast.notice.failed ? Text.Wrap : Text.NoWrap
                    font.family: Theme.textFamily
                    // A long screen name makes the line a little smaller.
                    fontSizeMode: toast.notice.failed ? Text.FixedSize : Text.HorizontalFit
                    minimumPixelSize: Theme.sizeLabel
                    font.pixelSize: Theme.sizeCardTitle
                    font.weight: Theme.weightHeavy
                    font.features: { "tnum": 1 }
                    color: Theme.text
                }
                Text {
                    width: parent.width
                    text: toast.notice.place
                    visible: text !== ""
                    elide: Text.ElideMiddle
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeLabel
                    font.weight: Theme.weightBold
                    color: Theme.textMuted
                }
            }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: Theme.toastBar
            color: Theme.background
        }
        Rectangle {
            id: bar
            property real progress: 1
            anchors.left: parent.left
            anchors.bottom: parent.bottom
            width: parent.width * progress
            height: Theme.toastBar
            color: toast.notice.failed ? Theme.danger : Theme.accentSoft
        }
    }

    Accessible.role: Accessible.AlertMessage
    Accessible.name: notice.title + " " + notice.detail
}
