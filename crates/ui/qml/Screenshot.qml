// `--screenshot PATH`: once the window has settled, save it as a PNG and
// quit, with status 1 if that fails. Does nothing when `path` is empty.
import QtQuick

Timer {
    property Item target
    property string path: ""

    interval: 1500
    running: path !== ""
    onTriggered: {
        const started = target.grabToImage(result => {
            const saved = result.saveToFile(path);
            if (!saved)
                console.error("furikaerukoto-ui: cannot save screenshot to", path);
            Qt.exit(saved ? 0 : 1);
        });
        if (!started) {
            console.error("furikaerukoto-ui: cannot take a screenshot");
            Qt.exit(1);
        }
    }
}
