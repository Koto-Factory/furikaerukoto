// Every colour, size and spacing the window uses. Components read only from
// here, never literal values; this file reads from Kirigami so the window
// follows the system theme.
pragma Singleton

import QtQuick
import org.kde.kirigami as Kirigami

QtObject {
    // Window
    readonly property int windowWidth: Kirigami.Units.gridUnit * 30
    readonly property int windowHeight: Kirigami.Units.gridUnit * 26
    readonly property int windowMinimumWidth: Kirigami.Units.gridUnit * 20
    readonly property int windowMinimumHeight: Kirigami.Units.gridUnit * 16

    // Spacing
    readonly property int spacing: Kirigami.Units.largeSpacing
    readonly property int smallSpacing: Kirigami.Units.smallSpacing

    // State indicator
    readonly property int indicatorSize: Kirigami.Units.iconSizes.small
    readonly property real indicatorRadius: indicatorSize / 2
    readonly property real stateFontSize: Kirigami.Theme.defaultFont.pointSize * 1.25
    readonly property int stateFontWeight: Font.Bold

    // Colours, by meaning
    readonly property color recordingColor: Kirigami.Theme.positiveTextColor
    readonly property color busyColor: Kirigami.Theme.neutralTextColor
    readonly property color errorColor: Kirigami.Theme.negativeTextColor
    readonly property color inactiveColor: Kirigami.Theme.disabledTextColor
    readonly property color secondaryTextColor: Kirigami.Theme.disabledTextColor

    // The indicator colour for a `DaemonStatus.stateKind`.
    function stateColor(kind) {
        switch (kind) {
        case "recording":
            return recordingColor;
        case "starting":
        case "connecting":
            return busyColor;
        case "error":
        case "unreachable":
        case "unknown":
            return errorColor;
        default:
            return inactiveColor;
        }
    }
}
