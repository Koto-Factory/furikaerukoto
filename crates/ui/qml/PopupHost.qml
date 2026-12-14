// `--popup`: the popup process (ADR 0013). No window: it follows the
// daemon's saves and shows the save popup as a layer-shell overlay. The
// overlay exists only while a popup shows, so the process stays small
// between saves. Without layer-shell (no layer-shell-qt, or a compositor
// such as GNOME that lacks the protocol) it quits; the daemon then keeps
// notifying.
import QtQuick
import fyi.yoroi.Furikaerukoto

Item {
    id: root

    // Compiled once at start; an overlay is created from it per popup.
    property Component overlayComponent: null
    property var overlay: null

    SaveNotice {
        id: notice
        onArrived: root.show()
    }

    Component.onCompleted: {
        // layer-shell-qt would silently fall back to an ordinary window.
        if (!notice.layerShellAvailable()) {
            console.warn("furikaerukoto-ui: popup: the compositor offers no layer-shell; no popup, notifications report saves");
            Qt.exit(0);
            return;
        }
        const component = Qt.createComponent("SaveOverlay.qml");
        if (component.status !== Component.Ready) {
            console.warn("furikaerukoto-ui: popup: no layer-shell overlay (layer-shell-qt missing?): " + component.errorString());
            Qt.exit(0);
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
