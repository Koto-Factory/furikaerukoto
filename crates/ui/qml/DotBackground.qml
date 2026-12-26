// The dotted page background: dots on a fixed grid.
import QtQuick

Rectangle {
    color: Theme.background

    Canvas {
        // A canvas keeps what it painted: another scheme needs a new one.
        readonly property color dot: Theme.backgroundDot

        anchors.fill: parent
        onDotChanged: requestPaint()
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d");
            ctx.reset();
            ctx.fillStyle = dot;
            const step = Theme.dotSpacing;
            for (let y = step / 2; y < height; y += step) {
                for (let x = step / 2; x < width; x += step) {
                    ctx.beginPath();
                    ctx.arc(x, y, Theme.dotRadius, 0, 2 * Math.PI);
                    ctx.fill();
                }
            }
        }
    }
}
