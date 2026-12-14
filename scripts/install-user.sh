#!/bin/sh
# Installs furikaerukoto for the current user (development install, until
# packages exist: #28). Builds release binaries and installs:
#
#   ~/.local/bin/furikaerukoto{,-daemon,-ui}
#   ~/.local/share/applications/fyi.yoroi.Furikaerukoto.desktop    (ADR 0005)
#   ~/.local/share/systemd/user/app-fyi.yoroi.Furikaerukoto.service (#18)
#   ~/.local/share/dbus-1/services/fyi.yoroi.Furikaerukoto.service  (activation)
#   ~/.local/share/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg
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
REPO=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TARGET=$REPO/target

DESKTOP_FILE=$DATA/applications/$APP_ID.desktop
UNIT_FILE=$DATA/systemd/user/$UNIT
DBUS_FILE=$DATA/dbus-1/services/$APP_ID.service
ICON_FILE=$DATA/icons/hicolor/scalable/apps/$APP_ID.svg

uninstall() {
    systemctl --user disable --now "$UNIT" 2>/dev/null || true
    rm -f "$UNIT_FILE" "$DBUS_FILE" "$DESKTOP_FILE" "$ICON_FILE" \
        "$BIN/furikaerukoto" "$BIN/furikaerukoto-daemon" "$BIN/furikaerukoto-ui"
    systemctl --user daemon-reload
    echo "removed furikaerukoto (config, state and clips are kept)"
}

install_with_bindir() { # src dst [extra sed script]
    mkdir -p "$(dirname "$2")"
    sed "s#@bindir@#$BIN#g" "$1" >"$2.tmp"
    if [ -n "${3:-}" ]; then
        sed -i -f "$3" "$2.tmp"
    fi
    chmod 644 "$2.tmp"
    mv "$2.tmp" "$2"
    echo "installed $2"
}

# The path goes into sed, a systemd unit (% and $ are special), a D-Bus
# service file and a quoted .desktop Exec: allow only plain characters.
case $BIN in
    *[!A-Za-z0-9/._\ -]*)
        echo "unsupported characters in $BIN; use a path of letters, digits, / . _ - and spaces" >&2
        exit 1
        ;;
esac

if [ "${1:-}" = --uninstall ]; then
    uninstall
    exit 0
elif [ $# -ne 0 ]; then
    echo "usage: $0 [--uninstall]" >&2
    exit 2
fi

# An explicit target dir: CARGO_TARGET_DIR would otherwise build elsewhere
# and old binaries in target/release could be installed.
cargo build --release --locked --manifest-path "$REPO/Cargo.toml" --target-dir "$TARGET" \
    -p furikaerukoto-daemon -p furikaerukoto-cli
mkdir -p "$BIN"
for exe in furikaerukoto-daemon furikaerukoto; do
    install -m 755 "$TARGET/release/$exe" "$BIN/$exe"
    echo "installed $BIN/$exe"
done
# The UI is optional: it needs Qt 6 to build (#17, ADR 0008).
if cargo build --release --locked --manifest-path "$REPO/Cargo.toml" --target-dir "$TARGET" \
    -p furikaerukoto-ui \
    && [ -x "$TARGET/release/furikaerukoto-ui" ]; then
    install -m 755 "$TARGET/release/furikaerukoto-ui" "$BIN/furikaerukoto-ui"
    echo "installed $BIN/furikaerukoto-ui"
    UI=yes
else
    UI=no
    # Never leave an old UI that may speak an outdated D-Bus API.
    rm -f "$BIN/furikaerukoto-ui"
    echo "skipped furikaerukoto-ui (build failed; needs Qt 6)" >&2
fi

if [ "$UI" = yes ]; then
    install_with_bindir "$REPO/data/$APP_ID.desktop.in" "$DESKTOP_FILE"
else
    install_with_bindir "$REPO/data/$APP_ID.desktop.in" "$DESKTOP_FILE" \
        "$REPO/scripts/desktop-without-ui.sed"
    echo "  (no window: the menu entry is hidden)"
fi
# The portal rejects the app ID unless Exec names an installed program.
exec_line=$(grep '^Exec=' "$DESKTOP_FILE")
case $exec_line in
    "Exec=\"$BIN/furikaerukoto-ui\"" | "Exec=\"$BIN/furikaerukoto-daemon\"")
        prog=${exec_line#Exec=\"}
        if [ ! -x "${prog%\"}" ]; then
            echo "$DESKTOP_FILE: Exec names a missing program: $exec_line" >&2
            exit 1
        fi
        ;;
    *)
        echo "$DESKTOP_FILE: unexpected Exec line(s): $exec_line" >&2
        exit 1
        ;;
esac
mkdir -p "$(dirname "$ICON_FILE")"
install -m 644 "$REPO/data/icons/hicolor/scalable/apps/$APP_ID.svg" "$ICON_FILE"
echo "installed $ICON_FILE"
install_with_bindir "$REPO/data/systemd/$UNIT" "$UNIT_FILE"
install_with_bindir "$REPO/data/dbus/$APP_ID.service" "$DBUS_FILE"

systemctl --user daemon-reload
systemctl --user enable "$UNIT"
echo
if systemctl --user is-active --quiet "$UNIT"; then
    echo "The daemon is running the old build. Restart it to use the new one:"
    echo "  systemctl --user restart $UNIT"
    exit 0
fi
echo "The daemon starts at your next login. To start it now:"
echo "  systemctl --user start $UNIT"
