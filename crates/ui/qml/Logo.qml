// The app mark: five rose petals around a green record dot on a dark
// rounded tile. Same drawing as the app icon
// (data/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg, or
// icons/monochrome.svg and forest.svg), in its
// 256-unit grid, scaled to the logo size.
import QtQuick
import QtQuick.Shapes

Item {
    id: logo

    implicitWidth: Theme.logoSize
    implicitHeight: Theme.logoSize

    readonly property color tile: Theme.logoTile
    readonly property color petal: Theme.logoPetal
    readonly property color dot: Theme.logoDot

    Item {
        width: 256
        height: 256
        scale: logo.width / 256
        transformOrigin: Item.TopLeft

        Rectangle {
            anchors.fill: parent
            radius: 64
            color: logo.tile
        }

        Repeater {
            model: 5

            Shape {
                required property int index

                width: 256
                height: 256
                rotation: index * 72
                preferredRendererType: Shape.CurveRenderer

                // Ellipse at (128, 77), radii 28 × 47.
                ShapePath {
                    strokeColor: "transparent"
                    fillColor: logo.petal
                    PathSvg { path: "M100 77a28 47 0 1 0 56 0a28 47 0 1 0 -56 0z" }
                }
            }
        }

        Rectangle {
            x: 128 - 24
            y: 128 - 24
            width: 48
            height: 48
            radius: 24
            color: logo.tile
        }

        Rectangle {
            x: 128 - 15
            y: 128 - 15
            width: 30
            height: 30
            radius: 15
            color: logo.dot
        }
    }
}
