// Every colour, font, size, radius and spacing the UI uses (ADR 0008).
// Components read only from here, never literal values. Values follow the
// design concept in docs/design/.
pragma Singleton

import QtQuick
import fyi.yoroi.Furikaerukoto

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

    // Colours: one palette per scheme (ADR 0028). Every scheme is light text
    // on dark fills; components rely on that.
    component Palette: QtObject {
        required property color background
        required property color backgroundPattern
        // What PatternBackground draws.
        required property string pattern
        required property color panel
        required property color accent
        required property color accentSoft
        required property color ink
        required property color text
        required property color textMuted
        required property color danger
        required property color gameColor
        required property color micColor
        required property color gameColorDim
        required property color micColorDim
        required property color inUse
        required property color logoTile
        required property color logoPetal
        required property color logoDot
    }

    // The design concept's, but with stars for its dots, and those in a blue of
    // their own: its #1E1D2B looks grey here (ADR 0031).
    readonly property Palette _indigo: Palette {
        background: "#0F142B"
        backgroundPattern: "#1D2348"
        pattern: "stars"
        panel: "#141C35"
        accent: "#504C7F"
        accentSoft: "#776D8F"
        ink: "#1E1D2B"
        text: "#EDEDED"
        textMuted: "#A6A6A6"
        danger: "#E39AAB"
        gameColor: "#E39AAB"
        micColor: "#93CFA8"
        gameColorDim: "#5A3541"
        micColorDim: "#30473A"
        inUse: "#93CFA8"
        logoTile: "#1f1519"
        logoPetal: "#e0607e"
        logoDot: "#6fd49a"
    }
    // Greys, but errors keep their colour so that they stand out.
    readonly property Palette _mono: Palette {
        background: "#121212"
        backgroundPattern: "#202020"
        pattern: "dots"
        panel: "#1C1C1C"
        accent: "#4F4F4F"
        accentSoft: "#858585"
        ink: "#202020"
        text: "#EDEDED"
        textMuted: "#A6A6A6"
        danger: "#E39AAB"
        gameColor: "#EDEDED"
        micColor: "#8C8C8C"
        gameColorDim: "#5C5C5C"
        micColorDim: "#383838"
        inUse: "#EDEDED"
        logoTile: "#1c1c1c"
        logoPetal: "#b8b8b8"
        logoDot: "#ffffff"
    }
    // Woodland greens, with amber for the game. Errors keep their colour here
    // too (#139).
    readonly property Palette _forest: Palette {
        background: "#0F1A14"
        backgroundPattern: "#1B2A20"
        pattern: "sprigs"
        panel: "#16241B"
        accent: "#3F6B4A"
        accentSoft: "#7F9F7A"
        ink: "#1B2A20"
        text: "#EDEDED"
        textMuted: "#A6A6A6"
        danger: "#E39AAB"
        gameColor: "#E6C67C"
        micColor: "#8CCB8F"
        gameColorDim: "#5C4D2B"
        micColorDim: "#2F4F36"
        inUse: "#8CCB8F"
        logoTile: "#14201a"
        logoPetal: "#8ccb8f"
        logoDot: "#e6c67c"
    }

    // The scheme in use. Follows config.toml by itself.
    readonly property Appearance appearance: Appearance {}
    Component.onCompleted: appearance.refresh()
    readonly property Palette palette: {
        switch (appearance.scheme) {
        case "mono":
            return _mono;
        case "forest":
            return _forest;
        default:
            return _indigo;
        }
    }
    readonly property string trayIcon: {
        switch (appearance.scheme) {
        case "mono":
            return "../icons/tray-mono.png";
        case "forest":
            return "../icons/tray-forest.png";
        default:
            return "../icons/tray.png";
        }
    }

    readonly property color background: palette.background
    readonly property color backgroundPattern: palette.backgroundPattern
    // Empty while the user has patterns turned off.
    readonly property string pattern: appearance.backgroundPattern ? palette.pattern : ""
    readonly property color panel: palette.panel
    readonly property color accent: palette.accent
    readonly property color accentSoft: palette.accentSoft
    readonly property color ink: palette.ink
    readonly property color text: palette.text
    readonly property color textMuted: palette.textMuted
    readonly property color danger: palette.danger
    readonly property color gameColor: palette.gameColor
    readonly property color micColor: palette.micColor
    readonly property color gameColorDim: palette.gameColorDim
    readonly property color micColorDim: palette.micColorDim
    readonly property color inUse: palette.inUse
    readonly property color logoTile: palette.logoTile
    readonly property color logoPetal: palette.logoPetal
    readonly property color logoDot: palette.logoDot

    // Made of the palette.
    readonly property color panelGlass: Qt.alpha(panel, 0.6)
    // Glass without a blur behind it (ADR 0026).
    readonly property color panelNearSolid: Qt.alpha(panel, 0.92)
    // The glass over the blurred pattern. Blurred by the concept's 14 px, a
    // small pattern is one even colour (ADR 0026, 0031): the background with
    // the pattern's share of the area mixed in.
    readonly property var patternShares: ({
            dots: 0.027,
            sprigs: 0.08,
            stars: 0.045
        })
    // `pattern` is empty while the pattern is off.
    readonly property real patternShare: patternShares[pattern] ?? 0
    readonly property color backgroundBlurred: Qt.tint(background, Qt.alpha(backgroundPattern, patternShare))
    readonly property color panelOverBlur: Qt.tint(backgroundBlurred, panelGlass)
    readonly property color glassBorder: Qt.alpha(text, 0.18)
    readonly property color glassBorderStrong: Qt.alpha(text, 0.3)
    readonly property color badgeGlass: Qt.alpha(background, 0.5)

    // Background patterns. Tiles above 64 px no longer blur to one colour.
    readonly property int patternTile: 64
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

    // Window buttons and edges (ADR 0033).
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
    readonly property int dialogWidth: 420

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
    readonly property int nowChangeHeight: 32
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
    readonly property color scrim: Qt.alpha(background, 0.8)
    readonly property color playerBar: Qt.alpha(background, 0.75)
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
