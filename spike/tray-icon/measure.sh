#!/bin/bash
# usage: measure.sh BIN THEME CYCLES — idle, then window open/close cycles via SNI Activate
bin=$1; theme=$2; n=${3:-5}
FURIKAERUKOTO_SPIKE_TRAY=1 QT_QPA_PLATFORMTHEME=$theme QT_FORCE_STDERR_LOGGING=1 "$bin" > "$(dirname $0)/m.log" 2>&1 & pid=$!
m() { printf '%-16s anon %6s kB  rss %6s kB  pss %6s kB\n' "$1" \
  $(awk '/RssAnon/{print $2}' /proc/$pid/status) $(awk '/VmRSS/{print $2}' /proc/$pid/status) $(awk '/^Pss:/{print $2}' /proc/$pid/smaps_rollup); }
sleep 3; m "idle (tray)"
uniq=$(busctl --user list --no-legend | awk -v p=$pid '$2==p && $1 ~ /^:/{print $1}' | paste -sd'|')
s=$(busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems | tr ' ' '\n' | tr -d '"' | grep -E "^($uniq)/" | cut -d/ -f1)
[ -z "$s" ] && { echo "not registered"; kill $pid; exit 1; }
for i in $(seq 1 $n); do
  busctl --user call $s /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 0 0; sleep 4; m "open #$i"
  busctl --user call $s /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 0 0; sleep 3; m "closed #$i"
done
kill $pid; wait $pid 2>/dev/null; grep -v '^qml: spike' "$(dirname $0)/m.log" | sort | uniq -c | head -8
