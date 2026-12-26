// A glass panel with a hairline border: the page's dots behind it are
// blurred (ADR 0026: worked out once in Theme, so it belongs on the dot
// background only). `solid` is the plain panel with an accent border (the
// selected card).
import QtQuick

Rectangle {
    property bool solid: false
    property int cornerRadius: Theme.radiusCard

    radius: cornerRadius
    color: solid ? Theme.panel : Theme.panelOverBlur
    border.width: solid ? Theme.borderWidth : Theme.hairline
    border.color: solid ? Theme.accentSoft : Theme.glassBorder

    Behavior on border.color { ColorAnimation { duration: Theme.fast } }
}
