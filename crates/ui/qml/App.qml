// The app (ADRs 0014, 0015): lives in the tray, keeps recording on while it
// runs, shows the save popup, and starts the window as its own process.
// No window of its own: what it shows besides the tray is the popup's
// layer-shell overlay, which exists only while a popup shows.
import QtQuick
import Qt.labs.platform as P
import fyi.yoroi.Furikaerukoto

Item {
    id: root

    // `--background` (autostart) leaves the window closed, tray or not.
    property bool showWindow: true

    // Compiled once at start; an overlay is created from it per popup.
    property Component overlayComponent: null
    property var overlay: null

    AppHost {
        id: host
        onQuitRequested: Qt.quit()
    }

    DaemonStatus {
        id: status
    }

    // The status line, or why the daemon could not be started (ADR 0016).
    readonly property string statusLine: host.startError !== "" && status.stateKind === "not-running"
        ? host.startError : status.trayText

    SaveNotice {
        id: notice
        onArrived: root.show()
    }

    P.SystemTrayIcon {
        id: tray
        visible: true
        // From the resources: the generic theme has no icon theme to name
        // it in (spike #81). Qt.labs.platform does not resolve a relative
        // icon URL: it silently shows an empty icon.
        icon.source: Qt.resolvedUrl(Theme.trayIcon)
        tooltip: "furikaerukoto · " + root.statusLine
            + (host.startWarning !== "" ? "\n" + host.startWarning : "")
        onActivated: reason => {
            if (reason === P.SystemTrayIcon.Trigger) {
                host.toggle();
            }
        }

        menu: P.Menu {
            P.MenuItem {
                text: root.statusLine
                enabled: false
            }
            // A daemon the app started itself (ADR 0016).
            P.MenuItem {
                text: "⚠ " + host.startWarning
                visible: host.startWarning !== ""
                enabled: false
            }
            P.MenuSeparator {}
            P.MenuItem {
                text: status.active ? "Pause recording" : "Resume recording"
                onTriggered: status.active ? host.pause() : host.resume()
            }
            P.MenuItem {
                text: "Save clip"
                enabled: status.stateKind === "recording" && !status.saving
                onTriggered: status.save()
            }
            P.MenuSeparator {}
            P.MenuItem {
                text: "Open furikaerukoto"
                onTriggered: host.activate()
            }
            P.MenuItem {
                text: "Quit"
                onTriggered: host.quit()
            }
        }
    }

    Component.onCompleted: {
        // The app icon outside our windows follows the colours (ADR 0028).
        Theme.appearance.keepIcon();
        // `available` is read once; a tray that comes up later is the host's
        // to notice. It never opens the window by itself (ADR 0018).
        host.start(root.showWindow, tray.available);
        startPopup();
    }

    // The save popup (ADR 0013). Without layer-shell there is none: the
    // daemon sees no popup on the bus and notifies instead.
    function startPopup() {
        // layer-shell-qt would silently fall back to an ordinary window.
        if (!notice.layerShellAvailable()) {
            console.warn("furikaerukoto-ui: the compositor offers no layer-shell; no popup, notifications report saves");
            return;
        }
        const component = Qt.createComponent("SaveOverlay.qml");
        if (component.status !== Component.Ready) {
            console.warn("furikaerukoto-ui: no layer-shell overlay (layer-shell-qt missing?): " + component.errorString());
            return;
        }
        overlayComponent = component;
        notice.follow();
    }

    function show() {
        if (overlay !== null) {
            // The overlay's toast hears `arrived` itself.
            return;
        }
        overlay = overlayComponent.createObject(null, { notice: notice });
        overlay.toast.dismissed.connect(root.dismiss);
        overlay.toast.show();
    }

    function dismiss() {
        if (overlay !== null) {
            overlay.destroy();
            overlay = null;
        }
    }
}
