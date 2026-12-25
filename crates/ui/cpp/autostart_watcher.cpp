#include "furikaerukoto-ui/cpp/autostart_watcher.h"

#include "furikaerukoto-ui/cpp/watch_paths.h"
#include "furikaerukoto-ui/src/settings_bridge.cxxqt.h"

void watch_autostart(Autostart& autostart, const QString& dir, const QString& file)
{
    watch_paths(autostart, dir, file, [&autostart]() { autostart.refresh(); });
}
