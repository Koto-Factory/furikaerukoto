// A tab that is not built yet.
import QtQuick

Item {
    id: page

    property string title: ""
    property string note: "coming soon"
    // Items placed in the page go below the note.
    default property alias extra: column.data

    Column {
        id: column
        anchors.centerIn: parent
        spacing: Theme.smallSpacing

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: page.title
            font.family: Theme.displayFamily
            font.pixelSize: Theme.sizeHeading
            color: Theme.text
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: page.note
            font.family: Theme.textFamily
            font.pixelSize: Theme.sizeBody
            font.weight: Theme.weightBold
            color: Theme.textMuted
        }
    }
}
