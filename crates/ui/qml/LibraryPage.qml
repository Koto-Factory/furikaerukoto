// The clip library (#67): clips grouped by day on the left, the selected
// clip on the right. Data and actions come from ClipLibrary.
import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Layouts
import fyi.yoroi.Furikaerukoto

FocusScope {
    id: page

    // The page is on screen and the window is active: re-read the clips
    // (also rolls the headings over at midnight).
    property bool active: false

    // The user wants to watch `entry`; the window shows the player.
    signal playRequested(var entry)
    // The window's corner radius, for the scrim behind the confirmation.
    property int windowRadius: 0
    property string selectedPath: ""
    // The clip the last failed rename, trash or delete was about.
    property string errorPath: ""

    // Both guard against teardown: the bindings run once more while
    // `library` is already gone, and threw TypeErrors on every exit.
    readonly property var flat: {
        const all = [];
        for (const g of (library?.groups ?? []))
            for (const c of g.clips)
                all.push(c);
        return all;
    }
    readonly property var selectedClip: {
        for (const c of (flat ?? []))
            if (c.path === selectedPath)
                return c;
        return null;
    }
    readonly property int columns: Math.max(1,
        Math.floor((scroller.width + Theme.gridGap) / (Theme.cardWidth + Theme.gridGap)))

    // The column Up and Down stay in, also past a shorter row; -1: that of the
    // selected clip. Any other way to select a clip or lay out the grid ends it.
    property int keptColumn: -1
    onSelectedPathChanged: keptColumn = -1
    onColumnsChanged: keptColumn = -1

    onActiveChanged: if (active) { library.refresh(); forceActiveFocus(); }
    onFlatChanged: if (selectedClip === null) selectedPath = flat.length > 0 ? flat[0].path : ""

    ClipLibrary {
        id: library
    }

    ConfirmDelete {
        id: confirmDelete
        windowRadius: page.windowRadius
        onConfirmed: path => page.deleteConfirmed(path)
    }

    // Opens the clip in the default player.
    function openExternal(path) {
        library.openExternal(path);
    }

    function moveSelection(step) {
        if (flat.length === 0)
            return;
        let i = flat.findIndex(c => c.path === selectedPath);
        i = Math.max(0, Math.min(flat.length - 1, (i < 0 ? 0 : i + step)));
        selectedPath = flat[i].path;
    }

    function moveRow(down) {
        const column = keptColumn < 0 ? library.columnOf(selectedPath, columns) : keptColumn;
        selectedPath = library.clipInNextRow(selectedPath, columns, column, down);
        keptColumn = column;
    }

    Keys.onLeftPressed: moveSelection(-1)
    Keys.onRightPressed: moveSelection(1)
    Keys.onUpPressed: moveRow(false)
    Keys.onDownPressed: moveRow(true)
    Keys.onPressed: event => {
        if (!selectedClip)
            return;
        if (event.key === Qt.Key_F2) {
            details.startEditing();
            event.accepted = true;
        } else if (event.key === Qt.Key_Delete) {
            trashSelected();
            event.accepted = true;
        }
    }

    // The clip to select once the one at `path` is gone.
    function neighbour(path) {
        const i = flat.findIndex(c => c.path === path);
        return flat[i + 1] ? flat[i + 1].path : (i > 0 ? flat[i - 1].path : "");
    }

    // Moves the selected clip to the trash and selects its neighbour.
    function trashSelected() {
        const path = selectedPath;
        const next = neighbour(path);
        if (library.trash(path))
            selectedPath = next;
        else
            errorPath = path;
    }

    // Deletes the clip for good, after ConfirmDelete (ADR 0030).
    function deleteConfirmed(path) {
        const next = path === selectedPath ? neighbour(path) : selectedPath;
        if (library.deleteForever(path))
            selectedPath = next;
        else
            errorPath = path;
        page.forceActiveFocus();
    }

    function renameSelected(path, name) {
        const renamed = library.rename(path, name);
        if (renamed !== "") {
            selectedPath = renamed;
            page.forceActiveFocus();
        } else {
            errorPath = path;
        }
    }

    Keys.onReturnPressed: if (selectedClip) playRequested(selectedClip)
    Keys.onEnterPressed: if (selectedClip) playRequested(selectedClip)

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.pagePadding
        anchors.rightMargin: Theme.pagePadding
        anchors.topMargin: Theme.spacing + Theme.tinySpacing
        spacing: Theme.columnGap

        // The grid; its scroll bar sits in the gap to the details panel.
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: library.count > 0

        Controls.ScrollBar {
            id: bar
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.left: parent.right
            anchors.leftMargin: (Theme.columnGap - width) / 2
            orientation: Qt.Vertical
            policy: Controls.ScrollBar.AsNeeded
            contentItem: Rectangle {
                implicitWidth: Theme.smallSpacing - 2
                radius: width / 2
                color: bar.pressed ? Theme.accentSoft : Theme.accent
                opacity: bar.active ? 1 : 0.5
            }
        }

        Flickable {
            id: scroller
            anchors.fill: parent
            contentWidth: width
            contentHeight: groupsColumn.implicitHeight + Theme.pagePadding
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            Controls.ScrollBar.vertical: bar

            Column {
                id: groupsColumn
                width: scroller.width
                spacing: Theme.sectionGap + Theme.spacing

                Repeater {
                    model: library.groups

                    Column {
                        id: group
                        required property var modelData
                        width: groupsColumn.width
                        spacing: Theme.sectionGap

                        Row {
                            spacing: Theme.spacing + 2
                            Text {
                                id: headingText
                                text: group.modelData.heading
                                font.family: Theme.displayFamily
                                font.pixelSize: Theme.sizeHeading
                                color: Theme.text
                                Accessible.role: Accessible.Heading
                            }
                            Text {
                                anchors.baseline: headingText.baseline
                                text: group.modelData.subtitle
                                font.family: Theme.textFamily
                                font.pixelSize: Theme.sizeBody
                                font.weight: Theme.weightBold
                                font.features: { "tnum": 1 }
                                color: Theme.textMuted
                            }
                        }

                        Grid {
                            columns: page.columns
                            columnSpacing: Theme.gridGap
                            rowSpacing: Theme.gridGap

                            Repeater {
                                model: group.modelData.clips
                                ClipCard {
                                    required property var modelData
                                    entry: modelData
                                    selected: modelData.path === page.selectedPath
                                    onClicked: {
                                        page.selectedPath = modelData.path;
                                        page.forceActiveFocus();
                                    }
                                    onPlayRequested: {
                                        page.selectedPath = modelData.path;
                                        page.playRequested(modelData);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        }

        // Empty library.
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: library.count === 0

            Column {
                anchors.centerIn: parent
                spacing: Theme.smallSpacing
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "no clips yet"
                    font.family: Theme.displayFamily
                    font.pixelSize: Theme.sizeHeading
                    color: Theme.text
                }
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: "press the save hotkey in a game, and the moment lands here"
                    font.family: Theme.textFamily
                    font.pixelSize: Theme.sizeBody
                    font.weight: Theme.weightBold
                    color: Theme.textMuted
                }
            }
        }

        DetailsPanel {
            id: details
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: Theme.panelWidth
            visible: page.selectedClip !== null
            entry: page.selectedClip
            onPlayRequested: page.playRequested(page.selectedClip)
            onTrimRequested: path => library.trim(path)
            onCopyRequested: path => library.copyFile(path)
            onShowRequested: path => library.showInFolder(path)
            onRenameRequested: (path, name) => page.renameSelected(path, name)
            onTrashRequested: path => page.trashSelected()
            onDeleteRequested: confirmDelete.ask(page.selectedClip)
            errorText: page.errorPath === page.selectedPath ? library.actionError : ""
        }
    }
}
