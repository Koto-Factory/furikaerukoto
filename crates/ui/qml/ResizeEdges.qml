// Invisible strips along every edge and corner of a frameless window; a
// press hands the resize to the compositor (ADR 0010). Off while the window
// is maximised or full screen.
import QtQuick

Item {
    id: frame

    required property Window window

    readonly property int margin: Theme.resizeMargin

    enabled: window.visibility === Window.Windowed
    visible: enabled

    component Strip: MouseArea {
        required property int edge

        acceptedButtons: Qt.LeftButton
        onPressed: frame.window.startSystemResize(edge)
    }

    Strip { // top
        edge: Qt.TopEdge
        cursorShape: Qt.SizeVerCursor
        x: frame.margin; y: 0
        width: parent.width - 2 * frame.margin; height: frame.margin
    }
    Strip { // bottom
        edge: Qt.BottomEdge
        cursorShape: Qt.SizeVerCursor
        x: frame.margin; y: parent.height - frame.margin
        width: parent.width - 2 * frame.margin; height: frame.margin
    }
    Strip { // left
        edge: Qt.LeftEdge
        cursorShape: Qt.SizeHorCursor
        x: 0; y: frame.margin
        width: frame.margin; height: parent.height - 2 * frame.margin
    }
    Strip { // right
        edge: Qt.RightEdge
        cursorShape: Qt.SizeHorCursor
        x: parent.width - frame.margin; y: frame.margin
        width: frame.margin; height: parent.height - 2 * frame.margin
    }
    Strip { // top left
        edge: Qt.TopEdge | Qt.LeftEdge
        cursorShape: Qt.SizeFDiagCursor
        x: 0; y: 0
        width: frame.margin; height: frame.margin
    }
    Strip { // top right
        edge: Qt.TopEdge | Qt.RightEdge
        cursorShape: Qt.SizeBDiagCursor
        x: parent.width - frame.margin; y: 0
        width: frame.margin; height: frame.margin
    }
    Strip { // bottom left
        edge: Qt.BottomEdge | Qt.LeftEdge
        cursorShape: Qt.SizeBDiagCursor
        x: 0; y: parent.height - frame.margin
        width: frame.margin; height: frame.margin
    }
    Strip { // bottom right
        edge: Qt.BottomEdge | Qt.RightEdge
        cursorShape: Qt.SizeFDiagCursor
        x: parent.width - frame.margin; y: parent.height - frame.margin
        width: frame.margin; height: frame.margin
    }
}
