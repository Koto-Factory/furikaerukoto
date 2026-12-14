// The window: header with tabs, one page per tab (ADR 0008). It has no
// native frame; the header is its title bar (ADR 0010), and its corners are
// rounded while it is not maximised (ADR 0011).
import QtQuick
import QtQuick.Effects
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
    // Transparent, so the rounded corners show the desktop (ADR 0011).
    color: "transparent"
    visible: true

    // The tab shown first: the library, until "now" exists.
    property int currentTab: 1
    property string screenshotPath: ""

    // Square while maximised or full screen, and for --screenshot: an item
    // grab under the offscreen platform comes out empty through a layer.
    readonly property int radius: visibility === Window.Windowed && screenshotPath === ""
        ? Theme.radiusWindow : 0

    Screenshot {
        target: root.contentItem
        path: root.screenshotPath
    }

    // The app's end of this window process (ADR 0015).
    WindowLink {
        id: link
        onRaiseRequested: {
            if (root.visibility === Window.Minimized)
                root.showNormal();
            root.raise();
            root.requestActivate();
        }
        onCloseRequested: root.close()
    }

    Component.onCompleted: link.connect()

    // The mask's shape; drawn only into the layer below.
    Rectangle {
        id: windowMask
        anchors.fill: parent
        radius: root.radius
        color: "black"
        visible: false
        layer.enabled: true
    }

    // Everything in the window, masked to the rounded shape while the
    // corners are rounded.
    Item {
        anchors.fill: parent
        layer.enabled: root.radius > 0
        layer.effect: MultiEffect {
            maskEnabled: true
            maskSource: windowMask
            maskThresholdMin: 0.5
            maskSpreadAtMin: 1.0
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

                    PillButton {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: "quit furikaerukoto"
                        fill: Theme.ink
                        onClicked: link.quitApp()
                    }
                }
            }
        }

        // Above the content, so the edges win over what lies under them.
        ResizeEdges {
            anchors.fill: parent
            window: root
        }
    }

    // The window's edge: no shadow, so a hairline keeps it apart from the
    // wallpaper.
    Rectangle {
        anchors.fill: parent
        radius: root.radius
        color: "transparent"
        border.width: Theme.hairline
        border.color: Theme.glassBorder
        visible: root.radius > 0
    }

    Shortcut { sequence: "Ctrl+1"; onActivated: root.currentTab = 0 }
    Shortcut { sequence: "Ctrl+2"; onActivated: root.currentTab = 1 }
    Shortcut { sequence: "Ctrl+3"; onActivated: root.currentTab = 2 }
    // Quits the app, which stops recording (ADR 0014); closing the window
    // only returns to the tray.
    Shortcut { sequence: "Ctrl+Q"; onActivated: link.quitApp() }
}
