// Config watching for the popup process (ADR 0013): QFileSystemWatcher's
// signals are private, so cxx-qt cannot connect to them; this connects them
// in C++. Events only (inotify), no polling.
#pragma once

#include <QtCore/QString>

class SaveNotice;

void watch_config(SaveNotice& notice, const QString& dir, const QString& file);
