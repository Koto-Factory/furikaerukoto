// Every colour, font, size, radius and spacing the UI uses (ADR 0008).
// Components read only from here, never literal values. Values follow the
// design concept in docs/design/.
pragma Singleton

import QtQuick

QtObject {
    id: theme

    // Fonts, bundled as Qt resources (fonts/, OFL).
    readonly property FontLoader _regular: FontLoader { source: "../fonts/MPLUSRounded1c-Regular.ttf" }
    readonly property FontLoader _medium: FontLoader { source: "../fonts/MPLUSRounded1c-Medium.ttf" }
    readonly property FontLoader _bold: FontLoader { source: "../fonts/MPLUSRounded1c-Bold.ttf" }
    readonly property FontLoader _extraBold: FontLoader { source: "../fonts/MPLUSRounded1c-ExtraBold.ttf" }
    readonly property FontLoader _pop: FontLoader { source: "../fonts/MochiyPopOne-Regular.ttf" }

    readonly property string textFamily: _regular.font.family
    readonly property string displayFamily: _pop.font.family

    // Weights used with textFamily.
    readonly property int weightRegular: Font.Normal
    readonly property int weightMedium: Font.Medium
    readonly property int weightBold: Font.Bold
    readonly property int weightHeavy: Font.ExtraBold

    // Text sizes (pixels).
    readonly property int sizeSmall: 12
    readonly property int sizeLabel: 13
    readonly property int sizeBody: 14
    readonly property int sizeCardTitle: 15
    readonly property int sizeButton: 16
    readonly property int sizeBrand: 20
    readonly property int sizeSubheading: 22
    readonly property int sizePanelHeading: 26
    readonly property int sizeHeading: 28
    readonly property int sizeHero: 96
    readonly property int sizeHeroCompact: 52
    readonly property real brandSubtitleSpacing: 1.4

    // Colours.
    readonly property color background: "#0F142B"
    readonly property color backgroundDot: "#1E1D2B"
    readonly property color panel: "#141C35"
    readonly property color panelGlass: Qt.rgba(20 / 255, 28 / 255, 53 / 255, 0.6)
    // Glass without a blur behind it (ADR 0026).
    readonly property color panelNearSolid: Qt.rgba(20 / 255, 28 / 255, 53 / 255, 0.92)
    // The glass over the blurred dot grid. Blurred by the concept's 14 px,
    // the grid is one even colour (ADR 0026): the background with the dots'
    // share of its area mixed in.
    readonly property real dotShare: Math.PI * dotRadius * dotRadius / (dotSpacing * dotSpacing)
    readonly property color backgroundBlurred: Qt.tint(background, Qt.alpha(backgroundDot, dotShare))
    readonly property color panelOverBlur: Qt.tint(backgroundBlurred, panelGlass)
    readonly property color glassBorder: Qt.rgba(237 / 255, 237 / 255, 237 / 255, 0.18)
    readonly property color glassBorderStrong: Qt.rgba(237 / 255, 237 / 255, 237 / 255, 0.3)
    readonly property color badgeGlass: Qt.rgba(15 / 255, 20 / 255, 43 / 255, 0.5)
    readonly property color accent: "#504C7F"
    readonly property color accentSoft: "#776D8F"
    readonly property color ink: "#1E1D2B"
    readonly property color text: "#EDEDED"
    readonly property color textMuted: "#A6A6A6"
    readonly property color danger: "#E39AAB"
    readonly property color gameColor: "#E39AAB"
    readonly property color micColor: "#93CFA8"
    readonly property color gameColorDim: "#5A3541"
    readonly property color micColorDim: "#30473A"

    // Dotted background.
    readonly property int dotSpacing: 32
    readonly property real dotRadius: 3

    // Layout.
    readonly property int windowWidth: 1280
    readonly property int windowHeight: 880
    readonly property int windowMinimumWidth: 960
    readonly property int windowMinimumHeight: 600
    readonly property int pagePadding: 40
    readonly property int headerHeight: 80
    readonly property int columnGap: 32
    readonly property int gridGap: 24
    readonly property int sectionGap: 20
    readonly property int spacing: 12
    readonly property int smallSpacing: 8
    readonly property int tinySpacing: 4

    // Shapes.
    readonly property int borderWidth: 3
    readonly property int hairline: 1
    readonly property int radiusCard: 20
    readonly property int radiusPanel: 24
    readonly property int radiusThumb: 12
    readonly property int radiusWindow: 15

    // Header.
    readonly property int logoSize: 40
    readonly property int tabWidth: 120
    readonly property int tabHeight: 44

    // Window buttons and edges (ADR 0010).
    readonly property int windowButtonSize: 36
    readonly property int windowGlyphSize: 12
    readonly property int windowGlyphStroke: 2
    readonly property int windowGlyphRadius: 2
    readonly property int resizeMargin: 6
    readonly property real windowShapeStartScale: 0.85

    // Clip cards.
    readonly property int cardWidth: 256
    readonly property int cardPadding: 10
    readonly property int thumbWidth: 236
    readonly property int thumbHeight: 133
    readonly property int playBadgeSize: 44
    readonly property int badgeBlur: 32

    // Details panel.
    readonly property int panelWidth: 352
    readonly property int panelPadding: 24
    readonly property int buttonHeight: 52
    readonly property int rowPadding: 8
    readonly property int rowRule: 2

    // The live buffer. "Compact" values are for the lowest window; pages
    // between the two heights mix them.
    readonly property int nowFullHeight: 790
    readonly property int nowCompactHeight: 520
    readonly property int nowTextWidth: 760
    readonly property int nowTextLines: 4
    readonly property int nowPanelPaddingSide: 35
    readonly property int nowPanelPaddingTop: 28
    readonly property int nowPanelPaddingBottom: 32
    readonly property int nowPanelPaddingCompact: 16
    readonly property int nowGap: 16
    readonly property int nowAxisHeight: 20
    readonly property int nowSwatchSize: 16
    readonly property int nowSwatchRadius: 4
    readonly property int nowSwatchStroke: 2
    readonly property int nowButtonWidth: 380
    readonly property int nowButtonHeight: 72
    readonly property int waveBarWidth: 8
    readonly property int waveBarGap: 4
    readonly property int waveGameHeight: 96
    readonly property int waveGameHeightCompact: 56
    readonly property int waveMicHeight: 48
    readonly property int waveMicHeightCompact: 28
    readonly property int waveBoxInset: 12
    readonly property int waveBoxRadius: 16
    // Dash and gap, in stroke widths.
    readonly property var dashPattern: [2.5, 2]
    readonly property var dashPatternSmall: [2, 1.5]

    // Settings.
    readonly property int settingsWidth: 760
    readonly property int switchWidth: 60
    readonly property int switchHeight: 34
    readonly property int controlHeight: 40
    readonly property int numberWidth: 104
    readonly property int radioSize: 24
    readonly property int progressHeight: 14
    readonly property real disabledOpacity: 0.4

    // Clip player (ADR 0027). The bars keep the text readable over the
    // picture in full screen.
    readonly property color scrim: Qt.rgba(15 / 255, 20 / 255, 43 / 255, 0.8)
    readonly property color playerBar: Qt.rgba(15 / 255, 20 / 255, 43 / 255, 0.75)
    readonly property color picture: "#000000"
    readonly property int playerMargin: 24
    readonly property int playerBarHeight: 60
    readonly property int playerButtonSize: 40
    readonly property int playerGlyphSize: 20
    readonly property int playerPillHeight: 36
    readonly property int playerVolumeWidth: 96
    readonly property int sliderTrack: 6
    readonly property int sliderKnob: 16
    readonly property int playerSkip: 5000
    readonly property int playerScrubInterval: 80
    readonly property int playerHideDelay: 2500

    // Save popup.
    readonly property int toastWidth: 400
    readonly property int toastHeight: 128
    readonly property int toastPadding: 16
    readonly property int toastThumbWidth: 160
    readonly property int toastThumbHeight: 90
    readonly property int toastBar: 6
    readonly property int toastMargin: 40
    readonly property int toastTitleSize: 24
    readonly property int toastSeconds: 4
    readonly property real toastStartScale: 0.9

    // Motion (milliseconds).
    readonly property int fast: 120
    readonly property int normal: 220
}
