#!/bin/bash
# usage: click.sh BIN theme — Activate (left click), then click "Pause" (id 2) and "Save" (id 3), then "Quit" (id 5)
QT_QPA_PLATFORMTHEME=$2 QT_FORCE_STDERR_LOGGING=1 "$1" tray.qml >c.log 2>&1 & pid=$!; sleep 2.5
uniq=$(busctl --user list --no-legend | awk -v p=$pid '$2==p && $1 ~ /^:/{print $1}' | paste -sd'|')
s=$(busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems | tr ' ' '\n' | tr -d '"' | grep -E "^($uniq)/" | cut -d/ -f1)
busctl --user call $s /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 100 100
busctl --user call $s /StatusNotifierItem org.kde.StatusNotifierItem ContextMenu ii 100 100 2>&1 | head -1
for id in 2 3 2 5; do busctl --user call $s /MenuBar com.canonical.dbusmenu Event isvu $id clicked s "" 0; sleep 0.3; done
sleep 0.5; kill -0 $pid 2>/dev/null && { echo "still running"; kill $pid; } || echo "quit ok"
wait $pid 2>/dev/null; grep -v roots c.log
