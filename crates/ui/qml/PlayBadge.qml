// The round play mark on thumbnails.
import QtQuick
import QtQuick.Shapes

Item {
    id: badge

    property bool highlighted: false

    implicitWidth: Theme.playBadgeSize
    implicitHeight: Theme.playBadgeSize

    Rectangle {
        anchors.fill: parent
        radius: width / 2
        color: badge.highlighted ? Theme.accent : Theme.badgeGlass
        border.width: Theme.borderWidth
        border.color: Theme.text
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeColor: "transparent"
            fillColor: Theme.text
            // Triangle, nudged right so it looks centred.
            startX: badge.width * 0.39; startY: badge.height * 0.27
            PathLine { x: badge.width * 0.77; y: badge.height * 0.5 }
            PathLine { x: badge.width * 0.39; y: badge.height * 0.73 }
            PathLine { x: badge.width * 0.39; y: badge.height * 0.27 }
        }
    }
}
