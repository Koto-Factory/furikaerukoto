// Process plumbing for the app and its window process (ADRs 0014, 0015)
// that cxx-qt-lib does not cover: the platform theme before Qt starts, the
// app's life without windows, and the window as a QProcess child.
#pragma once

#include <cstdint>

#include <QtCore/QString>

class AppHost;

// QT_QPA_PLATFORMTHEME=generic, before the QGuiApplication exists: Plasma's
// theme only has a widgets tray, which aborts without QApplication
// (spike #81). Qt 6.8 (Debian 13) tries the plugins of all candidate themes
// before the built-in generic one, so the variable alone still loads Plasma's
// there. The other candidates come from XDG_CURRENT_DESKTOP, which names no
// desktop until restore_current_desktop().
void use_generic_platform_theme();

// Once the QGuiApplication exists: gives XDG_CURRENT_DESKTOP its value back,
// for the processes the app starts. Does nothing in the other processes.
void restore_current_desktop();

// The app lives in the tray: closing the last window (a save popup) must
// not quit it.
void keep_running_without_windows();

// The window process ends with the app (SIGTERM on the parent's death). If
// the parent is already gone (`parent` is no longer our parent), exits.
void die_with_parent(std::int64_t parent);

// The icon of all windows of this process, now and later (ADR 0028). `usual`:
// it is the one the desktop shows for the app ID anyway, so it is only set in
// place of another. Taking an icon away does not work: Qt 6.12 then sends an
// image all the same.
void set_window_icon(const QString& path, bool usual);

// Starts `program --window` as a child of `host`. `theme` restores the
// user's QT_QPA_PLATFORMTHEME (`theme_set` false: unset). The exit, or a
// failed start, calls `host.windowExited()`. Returns whether it started.
bool start_window(AppHost& host, const QString& program, const QString& theme, bool theme_set);

// Sends SIGTERM to the running window process, if any.
void terminate_window(AppHost& host);
