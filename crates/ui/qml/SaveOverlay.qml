// The save popup as a layer-shell overlay: top right of the active monitor,
// above everything, never takes keyboard focus (ADR 0008). The surface is
// exactly the card, so it blocks no clicks next to it, and it is mapped
// only while the popup shows.
//
// Needs layer-shell-qt. Load it with a Loader: without the module the load
// fails, and there is no popup (the desktop notification still says it).
import QtQuick
import org.kde.layershell as LayerShell
import fyi.yoroi.Furikaerukoto

Window {
    id: overlay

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
        onActiveChanged: overlay.visible = active
    }
}
