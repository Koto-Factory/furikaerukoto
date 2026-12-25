// One QFileSystemWatcher per QObject, aimed at a folder and a file in it.
#pragma once

#include <QtCore/QFileSystemWatcher>
#include <QtCore/QString>
#include <QtCore/QStringList>

// Calls `changed` on the Qt thread on every change of `dir` or `file`
// (empty: not watched). The watcher is a child of `owner`. `changed` counts
// from the first call; later calls only re-aim: a replaced file drops out of
// the watcher, and the directory may have been created meanwhile.
template <typename Owner, typename Changed>
void watch_paths(Owner& owner, const QString& dir, const QString& file, Changed changed)
{
    auto* watcher =
        owner.template findChild<QFileSystemWatcher*>(QString(), Qt::FindDirectChildrenOnly);
    if (watcher == nullptr) {
        watcher = new QFileSystemWatcher(&owner);
        // The directory: the file is created, deleted or replaced (editors
        // that save by rename). The file: it is written in place.
        QObject::connect(watcher, &QFileSystemWatcher::directoryChanged, &owner, changed);
        QObject::connect(watcher, &QFileSystemWatcher::fileChanged, &owner, changed);
    }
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
