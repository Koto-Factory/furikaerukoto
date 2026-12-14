// Desktop actions for the clip library (#69) that cxx-qt-lib has no
// bindings for: opening a file in its default application and putting a
// file on the clipboard.
#pragma once

#include <QtCore/QString>

// Opens the local file or folder `path` with the desktop's default
// application (play = default player, ADR 0008). false if nothing opened it.
bool open_local_file(const QString& path);

// Puts the local file `path` on the clipboard as text/uri-list, the way
// file managers copy files: pasting it into a file manager, chat or upload
// field gives the file itself.
void copy_file_to_clipboard(const QString& path);
