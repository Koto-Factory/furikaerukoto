// The page background with the scheme's pattern (ADR 0031): small motifs in
// one colour on a fixed grid. Theme.patternShares has the area each covers;
// measure it again when a drawing changes.
import QtQuick

Rectangle {
    color: Theme.background

    Canvas {
        // A canvas keeps what it painted: another scheme needs a new one.
        readonly property color ink: Theme.backgroundPattern
        readonly property string pattern: Theme.pattern

        anchors.fill: parent
        onInkChanged: requestPaint()
        onPatternChanged: requestPaint()
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d");
            ctx.reset();
            ctx.fillStyle = ink;
            switch (pattern) {
            case "dots":
                repeat(ctx, Theme.dotSpacing, Theme.dotSpacing / 2, Theme.dotSpacing / 2, 0, dot);
                break;
            case "sprigs":
                repeat(ctx, Theme.patternTile, 16, 17, 25, sprig);
                repeat(ctx, Theme.patternTile, 48, 47, -35, sprig);
                break;
            case "stars":
                repeat(ctx, Theme.patternTile, 16, 16, 0, star);
                repeat(ctx, Theme.patternTile, 48, 48, 0, star);
                repeat(ctx, Theme.patternTile, 48, 16, 0, speck);
                repeat(ctx, Theme.patternTile, 16, 48, 0, speck);
                break;
            }
        }

        // Draws `motif` around (x, y) of every tile, turned by `angle` degrees.
        function repeat(ctx, tile, x, y, angle, motif) {
            const turn = angle * Math.PI / 180;
            // One tile more: a motif may reach in from outside.
            for (let top = y; top < height + tile; top += tile) {
                for (let left = x; left < width + tile; left += tile) {
                    ctx.save();
                    ctx.translate(left, top);
                    ctx.rotate(turn);
                    motif(ctx);
                    ctx.restore();
                }
            }
        }

        function disc(ctx, radius) {
            ctx.beginPath();
            ctx.arc(0, 0, radius, 0, 2 * Math.PI);
            ctx.fill();
        }

        function dot(ctx) {
            disc(ctx, Theme.dotRadius);
        }

        function speck(ctx) {
            disc(ctx, 1.6);
        }

        // Four points with hollow sides.
        function star(ctx) {
            const tip = 9;
            const waist = 1.2;
            ctx.beginPath();
            ctx.moveTo(0, -tip);
            ctx.quadraticCurveTo(waist, -waist, tip, 0);
            ctx.quadraticCurveTo(waist, waist, 0, tip);
            ctx.quadraticCurveTo(-waist, waist, -tip, 0);
            ctx.quadraticCurveTo(-waist, -waist, 0, -tip);
            ctx.fill();
        }

        // A stem with two pairs of leaves and one at the tip.
        function sprig(ctx) {
            ctx.fillRect(-0.65, -6, 1.3, 17);
            leaf(ctx, 6, 55);
            leaf(ctx, 6, -55);
            leaf(ctx, 0, 50);
            leaf(ctx, 0, -50);
            leaf(ctx, -4.5, 0);
        }

        // One leaf growing from the stem at `y`.
        function leaf(ctx, y, angle) {
            ctx.save();
            ctx.translate(0, y);
            ctx.rotate(angle * Math.PI / 180);
            ctx.beginPath();
            ctx.ellipse(-2.2, -9, 4.4, 9);
            ctx.fill();
            ctx.restore();
        }
    }
}
