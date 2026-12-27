// One audio track of the live buffer: a label and rounded bars centred on a
// line, oldest on the left. Bars before `keepFrom` are dimmed; levels below
// zero (nothing buffered yet) are not drawn.
import QtQuick

Column {
    id: wave

    property string label: ""
    property list<real> levels
    property int keepFrom: 0
    property real barsHeight: Theme.waveGameHeight
    property color fill: Theme.gameColor
    property color dimmed: Theme.gameColorDim

    Accessible.role: Accessible.Graphic
    Accessible.name: label + " sound in the buffer"

    Text {
        text: wave.label
        font.family: Theme.textFamily
        font.pixelSize: Theme.sizeLabel
        font.weight: Theme.weightHeavy
        color: Theme.textMuted
    }

    Item {
        id: row
        width: parent.width
        height: wave.barsHeight

        Repeater {
            // A count, not the list: the bars stay and only change height.
            model: wave.levels.length

            Rectangle {
                required property int index
                // When the list gets shorter, the last bars outlive their levels.
                readonly property real level: wave.levels[index] ?? -1

                visible: level >= 0
                x: Math.round(index * (row.width + Theme.waveBarGap) / wave.levels.length)
                y: (row.height - height) / 2
                width: Theme.waveBarWidth
                // Even, so every bar is centred on whole pixels.
                height: Math.max(width, 2 * Math.round(level * row.height / 2))
                radius: width / 2
                color: index < wave.keepFrom ? wave.dimmed : wave.fill
            }
        }
    }
}
