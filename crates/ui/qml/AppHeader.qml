// The top bar and the window's title bar (ADR 0010): brand on the left,
// tabs and window buttons on the right. Dragging an empty part moves the
// window; double-clicking it maximises or restores it.
import QtQuick
import QtQuick.Layouts

Item {
    id: header

    property var tabs: []
    property int currentIndex: 0

    signal tabActivated(int index)

    readonly property var window: Window.window
    readonly property bool maximised: window !== null
        && window.visibility === Window.Maximized

    function toggleMaximised() {
        if (maximised)
            window.showNormal();
        else
            window.showMaximized();
    }

    implicitHeight: Theme.headerHeight

    // Below the row, so the tabs and buttons take their own clicks.
    Item {
        id: dragArea

        anchors.fill: parent

        DragHandler {
            target: null
            grabPermissions: PointerHandler.CanTakeOverFromAnything
            onActiveChanged: if (active && header.window) header.window.startSystemMove()
        }
        TapHandler {
            acceptedButtons: Qt.LeftButton
            onDoubleTapped: header.toggleMaximised()
        }
    }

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

        Row {
            Layout.leftMargin: Theme.spacing
            spacing: Theme.tinySpacing

            WindowButton {
                kind: "minimise"
                onClicked: header.window.showMinimized()
            }
            WindowButton {
                kind: header.maximised ? "restore" : "maximise"
                onClicked: header.toggleMaximised()
            }
            WindowButton {
                kind: "close"
                onClicked: header.window.close()
            }
        }
    }
}
