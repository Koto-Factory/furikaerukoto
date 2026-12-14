// A round title-bar button: minimise, maximise, restore or close (ADR 0010).
import QtQuick
import QtQuick.Shapes
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: button

    // "minimise", "maximise", "restore" or "close".
    property string kind: "close"

    readonly property bool closing: kind === "close"
    readonly property color glyphColor: button.hovered || button.down
        ? (closing ? Theme.background : Theme.text) : Theme.textMuted

    implicitWidth: Theme.windowButtonSize
    implicitHeight: Theme.windowButtonSize
    activeFocusOnTab: true
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    text: kind
    Accessible.role: Accessible.Button
    Accessible.name: kind

    background: Rectangle {
        radius: width / 2
        color: !button.hovered && !button.down ? "transparent"
            : button.closing ? (button.down ? Qt.darker(Theme.danger, 1.2) : Theme.danger)
            : button.down ? Qt.darker(Theme.accent, 1.3) : Theme.accent
        border.width: Theme.borderWidth
        border.color: button.visualFocus ? Theme.text : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    contentItem: Item {
        Shape {
            id: glyph

            readonly property real size: Theme.windowGlyphSize
            readonly property real x0: (button.width - size) / 2
            readonly property real y0: (button.height - size) / 2
            // Restore draws two squares, each this much smaller than the glyph.
            readonly property real offset: size * 0.25

            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer

            // Minimise: one bar.
            ShapePath {
                strokeColor: button.kind === "minimise" ? button.glyphColor : "transparent"
                strokeWidth: Theme.windowGlyphStroke
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                startX: glyph.x0; startY: glyph.y0 + glyph.size / 2
                PathLine { x: glyph.x0 + glyph.size; y: glyph.y0 + glyph.size / 2 }
            }

            // Maximise: a square. Restore: its front square.
            ShapePath {
                strokeColor: button.kind === "maximise" || button.kind === "restore"
                    ? button.glyphColor : "transparent"
                strokeWidth: Theme.windowGlyphStroke
                fillColor: "transparent"
                joinStyle: ShapePath.RoundJoin
                PathRectangle {
                    x: glyph.x0
                    y: button.kind === "restore" ? glyph.y0 + glyph.offset : glyph.y0
                    width: button.kind === "restore" ? glyph.size - glyph.offset : glyph.size
                    height: width
                    radius: Theme.windowGlyphRadius
                }
            }

            // Restore: the corner of the square behind.
            ShapePath {
                strokeColor: button.kind === "restore" ? button.glyphColor : "transparent"
                strokeWidth: Theme.windowGlyphStroke
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                startX: glyph.x0 + glyph.offset; startY: glyph.y0
                PathLine { x: glyph.x0 + glyph.size; y: glyph.y0 }
                PathLine { x: glyph.x0 + glyph.size; y: glyph.y0 + glyph.size - glyph.offset }
            }

            // Close: a cross.
            ShapePath {
                strokeColor: button.closing ? button.glyphColor : "transparent"
                strokeWidth: Theme.windowGlyphStroke
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                startX: glyph.x0; startY: glyph.y0
                PathLine { x: glyph.x0 + glyph.size; y: glyph.y0 + glyph.size }
                PathMove { x: glyph.x0 + glyph.size; y: glyph.y0 }
                PathLine { x: glyph.x0; y: glyph.y0 + glyph.size }
            }
        }
    }
}
