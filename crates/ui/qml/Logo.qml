// The app mark: a rounded square with a turning-back arrow.
import QtQuick
import QtQuick.Shapes

Item {
    implicitWidth: Theme.logoSize
    implicitHeight: Theme.logoSize

    Rectangle {
        anchors.fill: parent
        anchors.margins: Theme.borderWidth / 2
        radius: Theme.radiusLogo
        color: Theme.accent
        border.width: Theme.borderWidth
        border.color: Theme.text
    }

    Shape {
        anchors.fill: parent
        scale: parent.width / 40
        transformOrigin: Item.TopLeft
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: Theme.text
            strokeWidth: 3.5
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: "M27 25a9 9 0 1 1 0-10" }
        }
        ShapePath {
            strokeColor: Theme.text
            strokeWidth: 3.5
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: "M28 9v7h-7" }
        }
    }
}
