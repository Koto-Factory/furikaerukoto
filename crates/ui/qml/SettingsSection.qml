// A titled group of settings; its children go below the title.
import QtQuick

Column {
    id: section

    property string title: ""

    spacing: Theme.spacing

    Text {
        text: section.title
        font.family: Theme.displayFamily
        font.pixelSize: Theme.sizeSubheading
        color: Theme.text
    }
}
