// The top bar: brand on the left, tabs on the right.
import QtQuick
import QtQuick.Layouts

Item {
    id: header

    property var tabs: []
    property int currentIndex: 0

    signal tabActivated(int index)

    implicitHeight: Theme.headerHeight

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.pagePadding
        anchors.rightMargin: Theme.pagePadding
        spacing: Theme.spacing

        Logo {}

        Column {
            Text {
                text: "furikaerukoto"
                font.family: Theme.displayFamily
                font.pixelSize: Theme.sizeBrand
                color: Theme.text
            }
            Text {
                text: "ふりかえること"
                font.family: Theme.textFamily
                font.pixelSize: Theme.sizeSmall
                font.weight: Theme.weightBold
                font.letterSpacing: Theme.brandSubtitleSpacing
                color: Theme.textMuted
            }
        }

        Item { Layout.fillWidth: true }

        Row {
            spacing: Theme.smallSpacing
            Accessible.role: Accessible.PageTabList

            Repeater {
                model: header.tabs
                TabPill {
                    required property string modelData
                    required property int index
                    text: modelData
                    current: index === header.currentIndex
                    onClicked: header.tabActivated(index)
                }
            }
        }
    }
}
