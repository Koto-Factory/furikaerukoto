// A coloured dot and the state text. Colours and sizes come from Theme.
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import fyi.yoroi.Furikaerukoto

RowLayout {
    id: indicator

    // `DaemonStatus.stateKind` and `stateText`.
    property string kind
    property string text

    spacing: Theme.smallSpacing

    Rectangle {
        Layout.preferredWidth: Theme.indicatorSize
        Layout.preferredHeight: Theme.indicatorSize
        Layout.alignment: Qt.AlignVCenter
        radius: Theme.indicatorRadius
        color: Theme.stateColor(indicator.kind)
    }

    Controls.Label {
        text: indicator.text
        font.pointSize: Theme.stateFontSize
        font.weight: Theme.stateFontWeight
    }
}
