// A round button of the clip player, with one of its glyphs.
import QtQuick
import QtQuick.Shapes
import QtQuick.Controls.Basic as Controls

Controls.AbstractButton {
    id: button

    // "play", "pause", "sound", "muted", "fullscreen", "windowed" or "close".
    property string kind: "play"

    // Drawn in a 24 × 24 box. A kind may be in only one of the two.
    readonly property var filled: ({
        play: "M7 4 L20 12 L7 20 Z",
        pause: "M6 4 H10 V20 H6 Z M14 4 H18 V20 H14 Z",
        sound: "M3 9 H7 L12 4 V20 L7 15 H3 Z",
        muted: "M3 9 H7 L12 4 V20 L7 15 H3 Z"
    })
    readonly property var stroked: ({
        sound: "M15.5 9 A4.5 4.5 0 0 1 15.5 15 M18 6 A8.5 8.5 0 0 1 18 18",
        muted: "M16 9.5 L21 14.5 M21 9.5 L16 14.5",
        fullscreen: "M4 9 V4 H9 M15 4 H20 V9 M20 15 V20 H15 M9 20 H4 V15",
        windowed: "M9 4 V9 H4 M20 9 H15 V4 M15 20 V15 H20 M4 15 H9 V20",
        close: "M6 6 L18 18 M18 6 L6 18"
    })

    implicitWidth: Theme.playerButtonSize
    implicitHeight: Theme.playerButtonSize
    activeFocusOnTab: true
    hoverEnabled: true
    // A click leaves the focus on the player, so Space keeps pausing.
    focusPolicy: Qt.TabFocus
    Accessible.role: Accessible.Button
    Accessible.name: text

    background: Rectangle {
        radius: height / 2
        color: button.down ? Qt.darker(Theme.accent, 1.3)
            : button.hovered ? Theme.accent : "transparent"
        border.width: button.visualFocus ? Theme.borderWidth : 0
        border.color: Theme.text
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    contentItem: Item {
        Shape {
            anchors.centerIn: parent
            width: 24
            height: 24
            scale: Theme.playerGlyphSize / 24
            preferredRendererType: Shape.CurveRenderer

            ShapePath {
                strokeColor: "transparent"
                fillColor: Theme.text
                PathSvg { path: button.filled[button.kind] ?? "" }
            }
            ShapePath {
                strokeColor: Theme.text
                strokeWidth: 2
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                PathSvg { path: button.stroked[button.kind] ?? "" }
            }
        }
    }
}
