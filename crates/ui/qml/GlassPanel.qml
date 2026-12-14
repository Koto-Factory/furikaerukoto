// A translucent panel with a hairline border; `solid` makes it opaque with
// an accent border (the selected card).
import QtQuick

Rectangle {
    property bool solid: false
    property int cornerRadius: Theme.radiusCard

    radius: cornerRadius
    color: solid ? Theme.panel : Theme.panelGlass
    border.width: solid ? Theme.borderWidth : Theme.hairline
    border.color: solid ? Theme.accentSoft : Theme.glassBorder

    Behavior on border.color { ColorAnimation { duration: Theme.fast } }
}
