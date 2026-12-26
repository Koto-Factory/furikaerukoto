// The live buffer (ADR 0022): how much is held, what it sounds like, and the
// save buttons. All texts and decisions come from LiveBuffer. Sizes shrink
// evenly from the design's to a compact set as the window gets lower.
import QtQuick
import QtQuick.Layouts
import fyi.yoroi.Furikaerukoto

FocusScope {
    id: page

    // The page can be seen: levels are read only then.
    property bool active: false

    // Guards against teardown, as in LibraryPage.
    readonly property var view: live?.view ?? ({})
    readonly property bool boxed: (view.legend ?? "") !== ""

    // 0 in the lowest window, 1 from the design's height on.
    readonly property real room: Math.max(0, Math.min(1,
        (height - Theme.nowCompactHeight) / (Theme.nowFullHeight - Theme.nowCompactHeight)))

    function mix(compact, full) {
        return Math.round(compact + (full - compact) * room);
    }

    onActiveChanged: {
        live.setActive(active);
        if (active)
            forceActiveFocus();
    }
    Component.onCompleted: live.setActive(active)

    LiveBuffer {
        id: live
    }

    component BigButton: PillButton {
        Layout.fillWidth: true
        Layout.preferredWidth: Theme.nowButtonWidth
        Layout.maximumWidth: Theme.nowButtonWidth
        implicitHeight: page.mix(Theme.buttonHeight, Theme.nowButtonHeight)
        textSize: Theme.sizeBrand
    }

    ColumnLayout {
        id: column
        anchors.fill: parent
        anchors.leftMargin: Theme.pagePadding
        anchors.rightMargin: Theme.pagePadding
        anchors.bottomMargin: page.mix(Theme.spacing, Theme.gridGap)
        spacing: 0

        // Spare height goes above and below: without the panel, evenly.
        Item {
            Layout.fillHeight: true
            Layout.preferredHeight: 1
        }

        Text {
            Layout.alignment: Qt.AlignHCenter
            text: page.view.caption ?? ""
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeCardTitle
            font.weight: Theme.weightBold
            color: Theme.textMuted
        }
        Text {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredHeight: font.pixelSize
            Layout.topMargin: page.mix(Theme.tinySpacing, Theme.smallSpacing)
            // Words reach below the line, digits don't.
            Layout.bottomMargin: page.view.timeline ? page.mix(Theme.smallSpacing, Theme.spacing)
                : page.mix(Theme.spacing, Theme.gridGap)
            verticalAlignment: Text.AlignVCenter
            text: page.view.hero ?? ""
            font.family: Theme.displayFamily
            font.pixelSize: page.mix(Theme.sizeHeroCompact, Theme.sizeHero)
            font.features: { "tnum": 1 }
            color: Theme.text
            Accessible.role: Accessible.Heading
        }
        Text {
            Layout.alignment: Qt.AlignHCenter
            Layout.maximumWidth: Theme.nowTextWidth
            horizontalAlignment: Text.AlignHCenter
            text: page.view.detail ?? ""
            wrapMode: Text.Wrap
            maximumLineCount: Theme.nowTextLines
            elide: Text.ElideRight
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeCardTitle
            font.weight: Theme.weightMedium
            font.features: { "tnum": 1 }
            color: page.view.failed ? Theme.danger : Theme.textMuted
        }

        // Another screen, and what that does to the buffer.
        RowLayout {
            Layout.fillHeight: false
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: page.mix(Theme.tinySpacing, Theme.spacing)
            spacing: Theme.smallSpacing
            visible: (page.view.changeLabel ?? "") !== ""

            PillButton {
                implicitWidth: implicitContentWidth + 2 * Theme.spacing
                implicitHeight: Theme.nowChangeHeight
                textSize: Theme.sizeBody
                text: page.view.changeLabel ?? ""
                Accessible.name: text + ", " + changeHint.text
                onClicked: live.changeScreen()
            }
            Text {
                id: changeHint
                text: page.view.changeHint ?? ""
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeBody
                font.weight: Theme.weightMedium
                color: Theme.textMuted
            }
        }

        GlassPanel {
            Layout.fillWidth: true
            Layout.topMargin: page.mix(Theme.nowGap, Theme.columnGap)
            implicitHeight: panelColumn.implicitHeight + panelColumn.anchors.topMargin
                + page.mix(Theme.nowPanelPaddingCompact, Theme.nowPanelPaddingBottom)
            visible: page.view.timeline ?? false
            cornerRadius: Theme.radiusPanel

            Column {
                id: panelColumn
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.leftMargin: Theme.nowPanelPaddingSide
                anchors.rightMargin: Theme.nowPanelPaddingSide
                anchors.topMargin: page.mix(Theme.nowPanelPaddingCompact, Theme.nowPanelPaddingTop)
                spacing: page.mix(Theme.tinySpacing, Theme.nowGap)

                Item {
                    width: parent.width
                    height: heading.implicitHeight

                    Text {
                        id: heading
                        text: page.view.heading ?? ""
                        font.family: Theme.displayFamily
                        font.pixelSize: Theme.sizeSubheading
                        color: Theme.text
                        Accessible.role: Accessible.Heading
                    }
                    Text {
                        id: legend
                        anchors.right: parent.right
                        anchors.baseline: heading.baseline
                        visible: page.boxed
                        text: page.view.legend ?? ""
                        font.family: Theme.textFamily
                        font.pixelSize: Theme.sizeBody
                        font.weight: Theme.weightBold
                        color: Theme.text
                    }
                    DashedBox {
                        anchors.right: legend.left
                        anchors.rightMargin: Theme.smallSpacing
                        anchors.verticalCenter: legend.verticalCenter
                        width: Theme.nowSwatchSize
                        height: Theme.nowSwatchSize
                        visible: page.boxed
                        cornerRadius: Theme.nowSwatchRadius
                        stroke: Theme.nowSwatchStroke
                        dashes: Theme.dashPatternSmall
                    }
                }

                Item {
                    id: timeline
                    width: parent.width
                    height: tracks.y + tracks.height

                    // As many bars as fit at the design's pitch.
                    readonly property int barCount: Math.max(1, Math.floor(
                        (width + Theme.waveBarGap) / (Theme.waveBarWidth + Theme.waveBarGap)))
                    onBarCountChanged: live.setBarCount(barCount)
                    Component.onCompleted: live.setBarCount(barCount)

                    Repeater {
                        model: page.view.ticks ?? []
                        Text {
                            required property var modelData
                            // Centred on its time, but inside the panel.
                            x: Math.max(0, Math.min(timeline.width - width,
                                modelData.at * timeline.width - width / 2))
                            text: modelData.label
                            font.family: Theme.textFamily
                            font.pixelSize: Theme.sizeLabel
                            font.weight: Theme.weightBold
                            font.features: { "tnum": 1 }
                            color: Theme.textMuted
                        }
                    }

                    // What the short save keeps.
                    DashedBox {
                        visible: page.boxed
                        x: Math.round(live.keepFrom * (timeline.width + Theme.waveBarGap)
                            / timeline.barCount) - Theme.waveBoxInset
                        width: timeline.width + Theme.waveBoxInset - x
                        y: tracks.y - Theme.smallSpacing
                        height: tracks.height + Theme.smallSpacing + Theme.waveBoxInset
                    }

                    Column {
                        id: tracks
                        y: Theme.nowAxisHeight + page.mix(Theme.smallSpacing, Theme.nowGap)
                        width: parent.width
                        spacing: page.mix(Theme.tinySpacing, Theme.smallSpacing)

                        Waveform {
                            width: parent.width
                            visible: levels.length > 0
                            label: "game"
                            levels: live.gameBars
                            keepFrom: page.boxed ? live.keepFrom : 0
                            barsHeight: page.mix(Theme.waveGameHeightCompact, Theme.waveGameHeight)
                            fill: Theme.gameColor
                            dimmed: Theme.gameColorDim
                        }
                        Waveform {
                            width: parent.width
                            visible: levels.length > 0
                            label: "mic"
                            levels: live.micBars
                            keepFrom: page.boxed ? live.keepFrom : 0
                            barsHeight: page.mix(Theme.waveMicHeightCompact, Theme.waveMicHeight)
                            fill: Theme.micColor
                            dimmed: Theme.micColorDim
                        }
                        Text {
                            width: parent.width
                            visible: text !== ""
                            text: page.view.silence ?? ""
                            horizontalAlignment: Text.AlignHCenter
                            font.family: Theme.textFamily
                            font.pixelSize: Theme.sizeBody
                            font.weight: Theme.weightBold
                            color: Theme.textMuted
                        }
                    }
                }
            }
        }

        RowLayout {
            // An empty layout would claim the spare height.
            visible: (page.view.showSave ?? false) || (page.view.startLabel ?? "") !== ""
            Layout.fillHeight: false
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: page.mix(Theme.sectionGap, Theme.pagePadding)
            spacing: Theme.columnGap

            BigButton {
                visible: text !== ""
                enabled: page.view.canSaveShort ?? false
                text: page.view.shortLabel ?? ""
                Accessible.name: page.view.shortSpoken ?? ""
                onClicked: live.saveShort()
            }
            BigButton {
                fill: Theme.ink
                visible: page.view.showSave ?? false
                enabled: page.view.canSaveAll ?? false
                text: page.view.allLabel ?? ""
                Accessible.name: page.view.allSpoken ?? ""
                onClicked: live.saveAll()
            }
            BigButton {
                visible: text !== ""
                text: page.view.startLabel ?? ""
                onClicked: live.startRecording()
            }
        }

        // How the last save went; keeps its line, so nothing jumps.
        Text {
            Layout.fillWidth: true
            Layout.topMargin: page.mix(Theme.tinySpacing, Theme.spacing)
            Layout.preferredHeight: Theme.nowAxisHeight
            horizontalAlignment: Text.AlignHCenter
            text: page.view.notice ?? ""
            elide: Text.ElideMiddle
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeBody
            font.weight: Theme.weightBold
            color: page.view.noticeFailed ? Theme.danger : Theme.text
        }

        Item {
            Layout.fillHeight: true
            Layout.preferredHeight: 1
        }

        Text {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: page.view.footer ?? ""
            elide: Text.ElideMiddle
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeLabel
            font.weight: Theme.weightBold
            font.features: { "tnum": 1 }
            color: Theme.textMuted
        }
    }
}
