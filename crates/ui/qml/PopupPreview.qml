// `--demo-popup`: the save popup over a stand-in game. Space or click shows
// the next sample (saved, then failed). How the real popup gets on top of
// games is #70.
import QtQuick
import fyi.yoroi.Furikaerukoto

Window {
    id: root

    property int sample: 0
    property string screenshotPath: ""

    Screenshot {
        target: root.contentItem
        path: root.screenshotPath
    }

    title: "furikaerukoto: save popup preview"
    width: 1280
    height: 720
    color: Theme.background
    visible: true

    SaveNotice {
        id: notice
    }

    function next() {
        notice.showSample(sample);
        sample += 1;
    }

    GameBackdrop {
        anchors.fill: parent
        focus: true
        Keys.onSpacePressed: root.next()
        TapHandler { onTapped: root.next() }
    }

    SaveToast {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: Theme.toastMargin
        notice: notice
    }

    Text {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: Theme.spacing
        text: "space or click: next sample"
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeLabel
        font.weight: Theme.weightBold
        color: Theme.textMuted
    }

    Component.onCompleted: next()
}
