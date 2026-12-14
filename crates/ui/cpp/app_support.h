// Process plumbing for the app and its window process (ADRs 0014, 0015)
// that cxx-qt-lib does not cover: the platform theme before Qt starts, the
// app's life without windows, and the window as a QProcess child.
#pragma once

#include <cstdint>

#include <QtCore/QString>

class AppHost;

// QT_QPA_PLATFORMTHEME=generic, before the QGuiApplication exists: Plasma's
// theme only has a widgets tray, which aborts without QApplication
// (spike #81).
void use_generic_platform_theme();

// The app lives in the tray: closing the last window (a save popup) must
// not quit it.
void keep_running_without_windows();

// The window process ends with the app (SIGTERM on the parent's death). If
// the parent is already gone (`parent` is no longer our parent), exits.
void die_with_parent(std::int64_t parent);

// Starts `program --window` as a child of `host`. `theme` restores the
// user's QT_QPA_PLATFORMTHEME (`theme_set` false: unset). The exit, or a
// failed start, calls `host.windowExited()`. Returns whether it started.
bool start_window(AppHost& host, const QString& program, const QString& theme, bool theme_set);

// Sends SIGTERM to the running window process, if any.
void terminate_window(AppHost& host);
