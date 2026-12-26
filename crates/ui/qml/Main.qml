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

    // The tab shown first (`--tab`).
    property int currentTab: 0
    property string screenshotPath: ""

    // The clip in the player, or null (ADR 0027).
    property var playing: null
    property bool playerFullScreen: false
    // What to go back to from the player's full screen.
    property int visibilityBefore: Window.Windowed

    function setPlayerFullScreen(on) {
        if (on === playerFullScreen)
            return;
        if (on) {
            visibilityBefore = visibility;
            showFullScreen();
            playerFullScreen = true;
        } else {
            playerFullScreen = false;
            // KWin drops "maximised" when it is asked for straight from full
            // screen, so go through normal.
            if (visibilityBefore !== Window.FullScreen)
                showNormal();
            if (visibilityBefore === Window.Maximized)
                showMaximized();
        }
    }

    function closePlayer() {
        if (playing === null)
            return;
        setPlayerFullScreen(false);
        playing = null;
        library.forceActiveFocus();
    }

    onCurrentTabChanged: closePlayer()
    // The compositor can end full screen too.
    onVisibilityChanged: visibility => {
        if (visibility === Window.Windowed || visibility === Window.Maximized)
            playerFullScreen = false;
    }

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

        PatternBackground {
            anchors.fill: parent
        }

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            AppHeader {
                id: header
                enabled: !root.playerFullScreen
                Layout.fillWidth: true
                tabs: ["now", "clips", "settings"]
                currentIndex: root.currentTab
                onTabActivated: index => root.currentTab = index
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: root.currentTab
                // Behind the player nothing takes clicks or the focus.
                enabled: root.playing === null

                NowPage {
                    // Asks the daemon for levels only while it can be seen.
                    active: root.currentTab === 0 && root.visible
                        && root.visibility !== Window.Minimized
                }
                LibraryPage {
                    id: library
                    active: root.currentTab === 1 && root.active
                    windowRadius: root.radius
                    onPlayRequested: entry => root.playing = entry
                }
                SettingsPage {
                    onQuitClicked: link.quitApp()
                }
            }
        }

        // The player. It exists only while a clip is open, and Qt Multimedia
        // is loaded with the first one.
        Loader {
            id: playerLoader
            anchors.fill: parent
            anchors.topMargin: root.playerFullScreen ? 0 : header.height
            focus: root.playing !== null
            active: root.playing !== null
            source: "ClipPlayer.qml"
            onLoaded: {
                item.entry = root.playing;
                item.fullScreen = Qt.binding(() => root.playerFullScreen);
                item.forceActiveFocus();
                item.start();
            }
            onStatusChanged: if (status === Loader.Error) {
                console.warn("furikaerukoto-ui: no player (Qt Multimedia missing?); using the default player");
                const path = root.playing.path;
                root.closePlayer();
                library.openExternal(path);
            }
        }
        Connections {
            target: playerLoader.item
            function onCloseRequested() { root.closePlayer(); }
            function onFullScreenRequested(on) { root.setPlayerFullScreen(on); }
            function onExternalRequested(path) { library.openExternal(path); }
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
