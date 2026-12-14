#!/bin/bash
# usage: menu.sh BIN QML theme — dumps SNI icon props and exported dbusmenu
QT_QPA_PLATFORMTHEME=$3 QT_FORCE_STDERR_LOGGING=1 "$1" "$2" >/dev/null 2>&1 & pid=$!; sleep 2.5
uniq=$(busctl --user list --no-legend | awk -v p=$pid '$2==p && $1 ~ /^:/{print $1}' | paste -sd'|')
it=$(busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems | tr ' ' '\n' | tr -d '"' | grep -E "^($uniq)/")
s=${it%%/*}; echo "item $it"
for p in IconName IconThemePath; do echo "  $p: $(busctl --user get-property $s /StatusNotifierItem org.kde.StatusNotifierItem $p 2>&1)"; done
echo "  pixmap bytes: $(busctl --user get-property $s /StatusNotifierItem org.kde.StatusNotifierItem IconPixmap 2>&1 | wc -c)"
busctl --user call $s /MenuBar com.canonical.dbusmenu GetLayout iias -- 0 -1 0 2>&1 | head -c 1500; echo
kill $pid; wait $pid 2>/dev/null
