// A rounded box with a dashed outline; QtQuick's Rectangle has none.
import QtQuick
import QtQuick.Shapes

Shape {
    id: box

    property real cornerRadius: Theme.waveBoxRadius
    property real stroke: Theme.borderWidth
    property var dashes: Theme.dashPattern

    preferredRendererType: Shape.CurveRenderer

    ShapePath {
        fillColor: Theme.ink
        strokeColor: Theme.accentSoft
        strokeWidth: box.stroke
        strokeStyle: ShapePath.DashLine
        dashPattern: box.dashes
        capStyle: ShapePath.FlatCap

        PathRectangle {
            // The stroke lies inside the box, as a CSS border does.
            x: box.stroke / 2
            y: box.stroke / 2
            width: box.width - box.stroke
            height: box.height - box.stroke
            radius: box.cornerRadius - box.stroke / 2
        }
    }
}
