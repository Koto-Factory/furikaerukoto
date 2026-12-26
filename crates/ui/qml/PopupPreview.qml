// `--demo-popup`: shows the save popup on the desktop with the sample
// results (saved, then failed), then quits. On real saves it is shown by
// #70.
import QtQuick
import fyi.yoroi.Furikaerukoto

Item {
    id: root

    property int sample: 0
    readonly property int samples: 2
    property string screenshotPath: ""

    SaveNotice {
        id: notice
    }

    Loader {
        id: overlay
        onLoaded: {
            item.toast.masked = root.screenshotPath === "";
            Qt.callLater(root.next);
        }
        onStatusChanged: if (status === Loader.Error) {
            console.error("furikaerukoto-ui: no layer-shell overlay (layer-shell-qt missing?); the popup cannot be shown");
            Qt.exit(1);
        }
        Component.onCompleted: setSource("SaveOverlay.qml", { notice: notice })
    }

    Connections {
        target: overlay.item ? overlay.item.toast : null
        function onDismissed() {
            root.next();
        }
    }

    Screenshot {
        target: overlay.item ? overlay.item.contentItem : null
        path: root.screenshotPath
    }

    function next() {

        if (sample >= samples) {
            Qt.quit();
            return;
        }
        notice.showSample(sample);
        sample += 1;
    }
}
