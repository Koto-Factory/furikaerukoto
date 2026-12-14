// Folder watching for the clip library (#69): QFileSystemWatcher's signals
// are private, so cxx-qt cannot connect to them; this connects them in C++.
#pragma once

#include <QtCore/QString>

class ClipLibrary;

void watch_folder(ClipLibrary& library, const QString& path);
