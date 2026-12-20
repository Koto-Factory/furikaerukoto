#include "furikaerukoto-ui/cpp/app_support.h"

#include <cstdlib>

#include <sys/prctl.h>
#include <csignal>
#include <unistd.h>

#include <QtCore/QCoreApplication>
#include <QtCore/QProcess>
#include <QtCore/QProcessEnvironment>
#include <QtGui/QGuiApplication>

#include "furikaerukoto-ui/src/app_bridge.cxxqt.h"

void use_generic_platform_theme()
{
    qputenv("QT_QPA_PLATFORMTHEME", "generic");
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
