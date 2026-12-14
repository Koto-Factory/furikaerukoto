#!/bin/bash
# usage: probe.sh BIN QML [theme]  — starts BIN, reports SNI registration, menu path, memory
bin=$1; qml=$2; theme=$3; log=$(mktemp -p "$(dirname "$0")" log.XXXX)
QT_QPA_PLATFORMTHEME=$theme QT_FORCE_STDERR_LOGGING=1 "$bin" "$qml" >"$log" 2>&1 &
pid=$!; sleep 3
if ! kill -0 $pid 2>/dev/null; then echo "DIED: $(grep -v roots "$log" | head -2 | tr '\n' ' ')"; exit; fi
uniq=$(busctl --user list --no-legend | awk -v p="$pid" '$2==p && $1 ~ /^:/ {print $1}')
items=$(busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems)
mine=$(echo "$items" | tr ' ' '\n' | tr -d '"' | grep -E "^($(echo $uniq | tr ' ' '|'))/|StatusNotifierItem-$pid-")
echo "registered: ${mine:-NO}"
if [ -n "$mine" ]; then svc=${mine%%/*}; path=/${mine#*/}
  [ "$svc" = "${svc#:}" ] || true
  for p in Id Title ToolTip Menu Status Category; do echo "  $p = $(busctl --user get-property "$svc" "$path" org.kde.StatusNotifierItem $p 2>&1 | head -c 160)"; done
  menu=$(busctl --user get-property "$svc" "$path" org.kde.StatusNotifierItem Menu 2>/dev/null | awk '{print $2}' | tr -d '"')
  [ -n "$menu" ] && echo "  menu layout: $(busctl --user call "$svc" "$menu" com.canonical.dbusmenu GetLayout iias 0 -1 0 2>&1 | grep -o '"label" s "[^"]*"' | tr '\n' ' ')"
fi
grep -E 'VmRSS|RssAnon|RssFile' /proc/$pid/status | tr -s ' \t' ' ' | tr '\n' ' '; echo
echo "PSS: $(awk '/^Pss:/{print $2" kB"}' /proc/$pid/smaps_rollup 2>/dev/null)"
kill $pid; wait $pid 2>/dev/null; echo "log: $(grep -v roots "$log" | head -3 | tr '\n' ' ')"; rm -f "$log"
