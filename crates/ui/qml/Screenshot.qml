// `--screenshot PATH`: once the window has settled, save it as a PNG and
// quit. Does nothing when `path` is empty.
import QtQuick

Timer {
    property Item target
    property string path: ""

    interval: 1500
    running: path !== ""
    onTriggered: target.grabToImage(result => {
        if (!result.saveToFile(path))
            console.error("furikaerukoto-ui: cannot save screenshot to", path);
        Qt.quit();
    })
}
