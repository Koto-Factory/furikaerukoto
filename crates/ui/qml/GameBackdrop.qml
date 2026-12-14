// A flat stand-in for a game, behind the popup preview.
import QtQuick
import QtQuick.Shapes

Rectangle {
    id: backdrop
    color: "#26344C"

    Rectangle {
        x: backdrop.width * 0.33 - width / 2
        y: backdrop.height * 0.42 - height / 2
        width: backdrop.height * 0.22
        height: width
        radius: width / 2
        color: "#C9A46B"
    }

    Shape {
        anchors.fill: parent
        scale: Math.max(backdrop.width / 1280, backdrop.height / 720)
        transformOrigin: Item.TopLeft
        ShapePath {
            fillColor: "#1C273A"
            strokeColor: "transparent"
            PathSvg { path: "M0 470 L180 330 L330 430 L520 250 L700 420 L860 340 L1040 450 L1280 300 L1280 720 L0 720Z" }
        }
        ShapePath {
            fillColor: "#131B29"
            strokeColor: "transparent"
            PathSvg { path: "M0 560 L240 470 L470 560 L700 480 L980 570 L1280 500 L1280 720 L0 720Z" }
        }
    }
}
