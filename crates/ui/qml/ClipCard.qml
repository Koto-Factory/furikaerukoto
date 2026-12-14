// One clip in the library grid: thumbnail with length, name and time.
import QtQuick
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: card

    required property var entry
    property bool selected: false

    signal playRequested()

    implicitWidth: Theme.cardWidth
    implicitHeight: column.implicitHeight + 2 * Theme.cardPadding
    hoverEnabled: true
    focusPolicy: Qt.NoFocus
    Accessible.name: (entry.named ? entry.name : "unnamed clip") + ", " + entry.length + ", " + entry.time

    onDoubleClicked: playRequested()

    background: GlassPanel {
        solid: card.selected
        border.color: card.selected ? Theme.accentSoft
            : card.hovered ? Theme.glassBorderStrong : Theme.glassBorder
    }

    contentItem: Item {
        Column {
            id: column
            x: Theme.cardPadding - card.leftPadding
            y: Theme.cardPadding - card.topPadding
            width: card.width - 2 * Theme.cardPadding
            spacing: Theme.cardPadding

            Item {
                width: parent.width
                height: width * Theme.thumbHeight / Theme.thumbWidth

                Thumbnail {
                    anchors.fill: parent
                    seed: card.entry.path
                    source: card.entry.thumbnail
                }

                PlayBadge {
                    anchors.centerIn: parent
                    highlighted: playArea.containsMouse
                    MouseArea {
                        id: playArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: card.playRequested()
                    }
                }

                Rectangle {
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: Theme.smallSpacing
                    width: lengthText.implicitWidth + 2 * Theme.cardPadding
                    height: lengthText.implicitHeight + Theme.tinySpacing
                    radius: height / 2
                    color: card.selected ? Theme.accent : Theme.badgeGlass
                    border.width: card.selected ? 2 : Theme.hairline
                    border.color: card.selected ? Theme.text : Theme.glassBorderStrong

                    Text {
                        id: lengthText
                        anchors.centerIn: parent
                        text: card.entry.length
                        font.family: Theme.textFamily
                        font.pixelSize: Theme.sizeLabel
                        font.weight: Theme.weightHeavy
                        font.features: { "tnum": 1 }
                        color: Theme.text
                    }
                }
            }

            Item {
                width: parent.width
                height: nameText.implicitHeight + Theme.tinySpacing

                Text {
                    id: nameText
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.tinySpacing
                    anchors.right: timeText.left
                    anchors.rightMargin: Theme.smallSpacing
                    text: card.entry.name
                    elide: Text.ElideRight
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeCardTitle
                    font.weight: Theme.weightHeavy
                    color: card.entry.named ? Theme.text : Theme.textMuted
                }
                Text {
                    id: timeText
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.tinySpacing
                    anchors.baseline: nameText.baseline
                    text: card.entry.time
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeSmall
                    font.weight: Theme.weightBold
                    font.features: { "tnum": 1 }
                    color: Theme.textMuted
                }
            }
        }
    }
}
