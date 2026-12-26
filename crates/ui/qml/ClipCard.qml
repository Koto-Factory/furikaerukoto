// One clip in the library grid: thumbnail with length, name and time.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Effects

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
                    id: thumb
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

                // The part of the thumbnail behind the badge, blurred.
                ShaderEffectSource {
                    id: behindBadge
                    anchors.fill: badge
                    visible: false
                    sourceItem: card.selected ? null : thumb
                    sourceRect: Qt.rect(badge.x, badge.y, badge.width, badge.height)
                }
                Item {
                    id: badgeMask
                    anchors.fill: badge
                    visible: false
                    layer.enabled: !card.selected
                    Rectangle { anchors.fill: parent; radius: badge.radius; color: "black" }
                }
                MultiEffect {
                    anchors.fill: badge
                    visible: !card.selected
                    source: behindBadge
                    autoPaddingEnabled: false
                    blurEnabled: true
                    blur: 1.0
                    blurMax: Theme.badgeBlur
                    // At lower settings some of the sharp picture stays visible.
                    blurMultiplier: 0.5
                    maskEnabled: true
                    maskSource: badgeMask
                    maskThresholdMin: 0.5
                    maskSpreadAtMin: 1.0
                }

                Rectangle {
                    id: badge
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
