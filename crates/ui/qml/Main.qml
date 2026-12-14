// The window: header with tabs, one page per tab (ADR 0008). It has no
// native frame; the header is its title bar (ADR 0010).
import QtQuick
import QtQuick.Layouts
import fyi.yoroi.Furikaerukoto

Window {
    id: root

    title: "furikaerukoto"
    flags: Qt.Window | Qt.FramelessWindowHint
    width: Theme.windowWidth
    height: Theme.windowHeight
    minimumWidth: Theme.windowMinimumWidth
    minimumHeight: Theme.windowMinimumHeight
    color: Theme.background
    visible: true

    // The tab shown first: the library, until "now" exists.
    property int currentTab: 1
    property string screenshotPath: ""

    Screenshot {
        target: root.contentItem
        path: root.screenshotPath
    }

    DotBackground {
        anchors.fill: parent
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        AppHeader {
            Layout.fillWidth: true
            tabs: ["now", "clips", "settings"]
            currentIndex: root.currentTab
            onTabActivated: index => root.currentTab = index
        }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: root.currentTab

            PlaceholderPage {
                title: "now"
                note: "the live buffer is coming soon"
            }
            LibraryPage {
                id: library
                active: root.currentTab === 1 && root.active
            }
            PlaceholderPage {
                title: "settings"
                note: "settings are coming soon"
            }
        }
    }

    // Above the content, so the edges win over what lies under them.
    ResizeEdges {
        anchors.fill: parent
        window: root
    }

    Shortcut { sequence: "Ctrl+1"; onActivated: root.currentTab = 0 }
    Shortcut { sequence: "Ctrl+2"; onActivated: root.currentTab = 1 }
    Shortcut { sequence: "Ctrl+3"; onActivated: root.currentTab = 2 }
}
