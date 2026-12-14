#include "furikaerukoto-ui/cpp/folder_watcher.h"

#include <QtCore/QFileSystemWatcher>

#include "furikaerukoto-ui/src/library_bridge.cxxqt.h"

void watch_folder(ClipLibrary& library, const QString& path)
{
    // One watcher per library, owned by it through the QObject tree.
    auto* watcher = library.findChild<QFileSystemWatcher*>(QString(), Qt::FindDirectChildrenOnly);
    if (watcher == nullptr) {
        watcher = new QFileSystemWatcher(&library);
        // directoryChanged fires on the Qt thread for every entry added,
        // removed or renamed (inotify on Linux). If the folder itself goes
        // away, the watcher drops it; the refresh this triggers aims it at
        // the nearest existing ancestor.
        QObject::connect(watcher, &QFileSystemWatcher::directoryChanged, &library,
                         [&library](const QString&) { library.refresh(); });
    }
    const QStringList current = watcher->directories();
    if (current.size() == 1 && current.first() == path) {
        return;
    }
    if (!current.isEmpty()) {
        watcher->removePaths(current);
    }
    if (!path.isEmpty()) {
        watcher->addPath(path);
    }
}
