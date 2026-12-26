#include "furikaerukoto-ui/cpp/config_watcher.h"

#include "furikaerukoto-ui/cpp/watch_paths.h"
#include "furikaerukoto-ui/src/appearance_bridge.cxxqt.h"
#include "furikaerukoto-ui/src/config_bridge.cxxqt.h"
#include "furikaerukoto-ui/src/popup_bridge.cxxqt.h"

void watch_config(SaveNotice& notice, const QString& dir, const QString& file)
{
    watch_paths(notice, dir, file, [&notice]() { notice.configChanged(); });
}

void watch_appearance(Appearance& appearance, const QString& dir, const QString& file)
{
    watch_paths(appearance, dir, file, [&appearance]() { appearance.refresh(); });
}

void watch_settings(Settings& settings, const QString& dir, const QString& file)
{
    watch_paths(settings, dir, file, [&settings]() { settings.refresh(); });
}
