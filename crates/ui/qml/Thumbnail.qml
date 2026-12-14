// A clip thumbnail: the frame the library made (#69), with rounded corners.
// Until it has loaded, or if there is none, it shows the concept's blurred
// colour field, varied per clip by `seed`.
import QtQuick
import QtQuick.Effects

Item {
    id: thumb

    property string seed: ""
    property url source: ""
    property int cornerRadius: Theme.radiusThumb

    readonly property bool loaded: image.status === Image.Ready

    // A stable 0..1 value per seed and slot, so each clip looks different.
    function hash(slot) {
        let h = 2166136261 ^ slot;
        for (let i = 0; i < seed.length; i++) {
            h ^= seed.charCodeAt(i);
            h = Math.imul(h, 16777619);
        }
        return ((h >>> 0) % 1000) / 1000;
    }

    Item {
        id: field
        anchors.fill: parent
        visible: false
        clip: true
        layer.enabled: true

        Rectangle { anchors.fill: parent; color: Theme.panel }
        Rectangle {
            width: thumb.width * 0.48; height: width; radius: width / 2
            x: thumb.width * (thumb.hash(1) * 0.55 - 0.2); y: -height * (0.1 + thumb.hash(6) * 0.4)
            color: Theme.accent
        }
        Rectangle {
            width: thumb.width * 0.5; height: width; radius: width / 2
            x: thumb.width * (0.4 + thumb.hash(2) * 0.45); y: thumb.height * (0.15 + thumb.hash(3) * 0.45)
            color: Theme.accentSoft; opacity: 0.75
        }
        Rectangle {
            width: thumb.width * 0.28; height: width; radius: width / 2
            x: thumb.width * (0.3 + thumb.hash(4) * 0.5); y: -height * (0.2 + thumb.hash(7) * 0.4)
            color: Theme.ink
        }
        Rectangle {
            width: thumb.width * 0.7; height: thumb.height * 0.46; radius: height / 2
            x: thumb.width * (thumb.hash(5) * 0.2 - 0.05); y: thumb.height * 0.75
            color: Theme.background
        }
    }

    Item {
        id: mask
        anchors.fill: parent
        visible: false
        layer.enabled: true
        Rectangle { anchors.fill: parent; radius: thumb.cornerRadius; color: "black" }
    }

    MultiEffect {
        anchors.fill: parent
        visible: !thumb.loaded
        source: field
        autoPaddingEnabled: false
        blurEnabled: true
        blur: 1.0
        blurMax: 32
        blurMultiplier: 0.5
        maskEnabled: true
        maskSource: mask
        maskThresholdMin: 0.5
        maskSpreadAtMin: 1.0
    }

    Image {
        id: image
        anchors.fill: parent
        visible: false
        source: thumb.source
        asynchronous: true
        fillMode: Image.PreserveAspectCrop
        sourceSize.width: 640
        layer.enabled: true
    }

    MultiEffect {
        anchors.fill: parent
        visible: thumb.loaded
        source: image
        autoPaddingEnabled: false
        maskEnabled: true
        maskSource: mask
        maskThresholdMin: 0.5
        maskSpreadAtMin: 1.0
    }
}
