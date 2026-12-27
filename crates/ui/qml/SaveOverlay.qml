// The save popup as a layer-shell overlay: top right of the active monitor,
// above everything, never takes keyboard focus (ADR 0008). The surface is
// exactly the card, so it blocks no clicks next to it, and it is mapped
// only while the popup shows.
//
// Needs layer-shell-qt. Load it at run time, never by its type name: without
// the module the load fails, and there is no popup (the desktop notification
// still says it).
import QtQuick
import org.kde.layershell as LayerShell
import fyi.yoroi.Furikaerukoto

Window {
    id: overlay
    // How the blur finds this window.
    objectName: "savePopup"

    required property SaveNotice notice
    readonly property alias toast: toast

    width: Theme.toastWidth
    height: Theme.toastHeight
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowDoesNotAcceptFocus
    // A top-level surface of its own: with a transient parent, Qt would
    // hold it back until that parent's window is shown.
    transientParent: null
    visible: false

    LayerShell.Window.scope: "furikaerukoto-save-popup"
    LayerShell.Window.layer: LayerShell.Window.LayerOverlay
    LayerShell.Window.anchors: LayerShell.Window.AnchorTop | LayerShell.Window.AnchorRight
    LayerShell.Window.margins: ({ left: 0, top: Theme.toastMargin, right: Theme.toastMargin, bottom: 0 })
    LayerShell.Window.keyboardInteractivity: LayerShell.Window.KeyboardInteractivityNone
    LayerShell.Window.exclusionZone: -1
    LayerShell.Window.activateOnShow: false
    LayerShell.Window.wantsToBeOnActiveScreen: true

    SaveToast {
        id: toast
        anchors.fill: parent
        notice: overlay.notice
        onActiveChanged: {
            if (active)
                blurred = overlay.notice.blurAvailable();
            overlay.visible = active;
        }
        onOpacityChanged: overlay.updateBlur()
        onScaleChanged: overlay.updateBlur()
    }

    // The compositor cannot fade its blur (ADR 0026): it is there while the
    // card is at least half opaque, in the card's current size.
    function updateBlur() {
        if (toast.blurred && visible && toast.opacity >= 0.5)
            notice.blurBehind(objectName, width, height, Theme.radiusPanel, toast.scale);
        else
            notice.clearBlur();
    }

    // Also when the compositor closes the surface, e.g. with its monitor.
    onVisibleChanged: updateBlur()
}
