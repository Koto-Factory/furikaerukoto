#include "furikaerukoto-ui/cpp/app_support.h"

#include <cstdlib>

#include <sys/prctl.h>
#include <csignal>
#include <unistd.h>

#include <QtCore/QByteArray>
#include <QtCore/QCoreApplication>
#include <QtCore/QProcess>
#include <QtCore/QProcessEnvironment>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>

#include "furikaerukoto-ui/src/app_bridge.cxxqt.h"

// The user's XDG_CURRENT_DESKTOP while use_generic_platform_theme() hides it.
static struct {
    bool hidden = false;
    bool was_set = false;
    QByteArray value;
} current_desktop;

void use_generic_platform_theme()
{
    qputenv("QT_QPA_PLATFORMTHEME", "generic");
    current_desktop = {true, qEnvironmentVariableIsSet("XDG_CURRENT_DESKTOP"),
                       qgetenv("XDG_CURRENT_DESKTOP")};
    // Qt's name for no particular desktop; unset, it would guess from other
    // variables.
    qputenv("XDG_CURRENT_DESKTOP", "X-Generic");
}

void restore_current_desktop()
{
    if (!current_desktop.hidden) {
        return;
    }
    if (current_desktop.was_set) {
        qputenv("XDG_CURRENT_DESKTOP", current_desktop.value);
    } else {
        qunsetenv("XDG_CURRENT_DESKTOP");
    }
    current_desktop.hidden = false;
}

void keep_running_without_windows()
{
    QGuiApplication::setQuitOnLastWindowClosed(false);
}

void die_with_parent(std::int64_t parent)
{
    prctl(PR_SET_PDEATHSIG, SIGTERM);
    // The app may have died before prctl took effect.
    if (static_cast<std::int64_t>(getppid()) != parent) {
        std::exit(0);
    }
}

static QProcess* window_process(AppHost& host)
{
    return host.findChild<QProcess*>(QString(), Qt::FindDirectChildrenOnly);
}

void set_window_icon(const QString& path, bool usual)
{
    if (usual && QGuiApplication::windowIcon().isNull()) {
        return;
    }
    QGuiApplication::setWindowIcon(QIcon(path));
}

bool start_window(AppHost& host, const QString& program, const QString& theme, bool theme_set)
{
    if (window_process(host) != nullptr) {
        return false;
    }
    auto* process = new QProcess(&host);
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    if (theme_set) {
        env.insert(QStringLiteral("QT_QPA_PLATFORMTHEME"), theme);
    } else {
        env.remove(QStringLiteral("QT_QPA_PLATFORMTHEME"));
    }
    env.insert(QStringLiteral("FURIKAERUKOTO_APP_PID"),
               QString::number(QCoreApplication::applicationPid()));
    process->setProcessEnvironment(env);
    process->setProcessChannelMode(QProcess::ForwardedChannels);
    auto done = [&host, process]() {
        process->deleteLater();
        process->setParent(nullptr);
        host.windowExited();
    };
    QObject::connect(process, &QProcess::finished, &host, done);
    QObject::connect(process, &QProcess::errorOccurred, &host,
                     [done](QProcess::ProcessError error) {
                         // Only a failed start gets no `finished`.
                         if (error == QProcess::FailedToStart) {
                             done();
                         }
                     });
    process->start(program, {QStringLiteral("--window")});
    return true;
}

void terminate_window(AppHost& host)
{
    if (QProcess* process = window_process(host)) {
        process->terminate();
    }
}
