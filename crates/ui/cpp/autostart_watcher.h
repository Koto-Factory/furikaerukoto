// Watching the autostart entry (#84), as config_watcher.h does for the
// config: events only (inotify), no polling.
#pragma once

#include <QtCore/QString>

class Autostart;

void watch_autostart(Autostart& autostart, const QString& dir, const QString& file);
