// Config watching for the popup (ADR 0013) and the settings page (#96):
// QFileSystemWatcher's signals are private, so cxx-qt cannot connect to
// them; this connects them in C++. Events only (inotify), no polling.
#pragma once

#include <QtCore/QString>

class SaveNotice;
class Settings;

void watch_config(SaveNotice& notice, const QString& dir, const QString& file);
void watch_settings(Settings& settings, const QString& dir, const QString& file);
