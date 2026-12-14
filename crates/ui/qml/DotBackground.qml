// The dotted page background: dots on a fixed grid.
import QtQuick

Rectangle {
    color: Theme.background

    Canvas {
        anchors.fill: parent
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d");
            ctx.reset();
            ctx.fillStyle = Theme.backgroundDot;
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
