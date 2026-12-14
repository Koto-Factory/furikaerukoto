#include "furikaerukoto-ui/cpp/config_watcher.h"

#include <QtCore/QFileSystemWatcher>

#include "furikaerukoto-ui/src/popup_bridge.cxxqt.h"

void watch_config(SaveNotice& notice, const QString& dir, const QString& file)
{
    // One watcher per notice, owned by it through the QObject tree.
    auto* watcher = notice.findChild<QFileSystemWatcher*>(QString(), Qt::FindDirectChildrenOnly);
    if (watcher == nullptr) {
        watcher = new QFileSystemWatcher(&notice);
        // The directory: the file is created, deleted or replaced (editors
        // that save by rename). The file: it is written in place.
        QObject::connect(watcher, &QFileSystemWatcher::directoryChanged, &notice,
                         [&notice](const QString&) { notice.configChanged(); });
        QObject::connect(watcher, &QFileSystemWatcher::fileChanged, &notice,
                         [&notice](const QString&) { notice.configChanged(); });
    }
    // Re-aimed after every change: a replaced file drops out of the watcher,
    // and the directory may have been created meanwhile.
    QStringList wanted;
    if (!dir.isEmpty()) {
        wanted << dir;
    }
    if (!file.isEmpty()) {
        wanted << file;
    }
    const QStringList current = watcher->directories() + watcher->files();
    if (current == wanted) {
        return;
    }
    if (!current.isEmpty()) {
        watcher->removePaths(current);
    }
    if (!wanted.isEmpty()) {
        watcher->addPaths(wanted);
    }
}
