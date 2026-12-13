#!/bin/sh
# Installs furikaerukoto for the current user (development install, until
# packages exist: #28). Builds release binaries and installs:
#
#   ~/.local/bin/furikaerukoto{,-daemon,-ui}
#   ~/.local/share/applications/fyi.yoroi.Furikaerukoto.desktop    (ADR 0005)
#   ~/.local/share/systemd/user/app-fyi.yoroi.Furikaerukoto.service (#18)
#   ~/.local/share/dbus-1/services/fyi.yoroi.Furikaerukoto.service  (activation)
#
# Then enables the unit, so the daemon starts at the next login. It does
# not start it now: starting it starts recording and may show the portal
# picker. Start it yourself with
#
#   systemctl --user start app-fyi.yoroi.Furikaerukoto.service
#
# Usage: scripts/install-user.sh [--uninstall]
#
# Only furikaerukoto's own files are written or removed.

set -eu

APP_ID=fyi.yoroi.Furikaerukoto
UNIT=app-$APP_ID.service
DATA=${XDG_DATA_HOME:-$HOME/.local/share}
case $DATA in /*) ;; *) DATA=$HOME/.local/share ;; esac
BIN=$HOME/.local/bin
REPO=$(cd "$(dirname "$0")/.." && pwd)

DESKTOP_FILE=$DATA/applications/$APP_ID.desktop
UNIT_FILE=$DATA/systemd/user/$UNIT
DBUS_FILE=$DATA/dbus-1/services/$APP_ID.service

uninstall() {
    systemctl --user disable --now "$UNIT" 2>/dev/null || true
    rm -f "$UNIT_FILE" "$DBUS_FILE" "$DESKTOP_FILE" \
        "$BIN/furikaerukoto" "$BIN/furikaerukoto-daemon" "$BIN/furikaerukoto-ui"
    systemctl --user daemon-reload
    echo "removed furikaerukoto (config, state and clips are kept)"
}

install_with_bindir() { # src dst
    mkdir -p "$(dirname "$2")"
    case $BIN in *'#'*) echo "cannot install under a path with '#': $BIN" >&2; exit 1 ;; esac
    sed "s#@bindir@#$BIN#g" "$1" >"$2.tmp"
    chmod 644 "$2.tmp"
    mv "$2.tmp" "$2"
    echo "installed $2"
}

if [ "${1:-}" = --uninstall ]; then
    uninstall
    exit 0
elif [ $# -ne 0 ]; then
    echo "usage: $0 [--uninstall]" >&2
    exit 2
fi

cargo build --release --locked --manifest-path "$REPO/Cargo.toml" \
    -p furikaerukoto-daemon -p furikaerukoto-cli
mkdir -p "$BIN"
for exe in furikaerukoto-daemon furikaerukoto; do
    install -m 755 "$REPO/target/release/$exe" "$BIN/$exe"
    echo "installed $BIN/$exe"
done
# The UI is optional: it needs Qt 6 and Kirigami to build (#17).
if cargo build --release --locked --manifest-path "$REPO/Cargo.toml" -p furikaerukoto-ui \
    && [ -x "$REPO/target/release/furikaerukoto-ui" ]; then
    install -m 755 "$REPO/target/release/furikaerukoto-ui" "$BIN/furikaerukoto-ui"
    echo "installed $BIN/furikaerukoto-ui"
else
    echo "skipped furikaerukoto-ui (build failed)" >&2
fi

install_with_bindir "$REPO/data/$APP_ID.desktop.in" "$DESKTOP_FILE"
install_with_bindir "$REPO/data/systemd/$UNIT" "$UNIT_FILE"
install_with_bindir "$REPO/data/dbus/$APP_ID.service" "$DBUS_FILE"

systemctl --user daemon-reload
systemctl --user enable "$UNIT"
echo
echo "The daemon starts at your next login. To start it now:"
echo "  systemctl --user start $UNIT"
