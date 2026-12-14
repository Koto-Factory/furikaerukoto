// A title-bar button: minimise, maximise, restore or close (ADR 0010). On
// hover a small shape grows behind its glyph: sunny, cookie or clover
// (ADR 0012).
import QtQuick
import QtQuick.Shapes
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: button

    // "minimise", "maximise", "restore" or "close".
    property string kind: "close"

    readonly property bool closing: kind === "close"
    readonly property bool lit: hovered || down
    readonly property color glyphColor: lit
        ? (closing ? Theme.background : Theme.text) : Theme.textMuted

    // The hover shape: a circle with `waves` soft waves of relative `depth`
    // around its edge, turned by `turn` radians (ADR 0012).
    readonly property int waves: kind === "minimise" ? 8 : closing ? 4 : 6
    readonly property real depth: kind === "minimise" ? 0.07 : closing ? 0.2 : 0.09
    readonly property real turn: closing ? Math.PI / 4 : 0
    // Leaves room for the focus ring's stroke inside the button.
    readonly property real shapeRadius: (Math.min(width, height) - Theme.borderWidth) / 2
    readonly property var outline: {
        const steps = 96;
        const cx = width / 2;
        const cy = height / 2;
        const points = [];
        for (let i = 0; i <= steps; ++i) {
            const t = 2 * Math.PI * i / steps;
            const r = shapeRadius * (1 - depth + depth * Math.cos(waves * (t - turn)));
            points.push(Qt.point(cx + r * Math.cos(t), cy + r * Math.sin(t)));
        }
        return points;
    }

    implicitWidth: Theme.windowButtonSize
    implicitHeight: Theme.windowButtonSize
    activeFocusOnTab: true
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    text: kind
    Accessible.role: Accessible.Button
    Accessible.name: kind

    background: Item {
        // The hover shape: fades in and grows to full size.
        Shape {
            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer
            opacity: button.lit ? 1 : 0
            scale: button.lit ? 1 : Theme.windowShapeStartScale
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            Behavior on scale { NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

            ShapePath {
                strokeColor: "transparent"
                fillColor: button.closing
                    ? (button.down ? Qt.darker(Theme.danger, 1.2) : Theme.danger)
                    : (button.down ? Qt.darker(Theme.accent, 1.3) : Theme.accent)
                PathPolyline { path: button.outline }
            }
        }

        // Keyboard focus: the same shape, outlined.
        Shape {
            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer
            visible: button.visualFocus

            ShapePath {
                strokeColor: Theme.text
                strokeWidth: Theme.borderWidth
                fillColor: "transparent"
                joinStyle: ShapePath.RoundJoin
                PathPolyline { path: button.outline }
            }
        }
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
