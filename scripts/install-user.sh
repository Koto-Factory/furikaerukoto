#!/bin/sh
# Removes a development install made by the old version of this script
# (#18). Install furikaerukoto with the Arch package instead (#28, ADR 0010):
#
#   cd packaging/arch && makepkg -si
#
# Files in ~/.local override the package's files in /usr, so run this once
# before installing the package. This script is deleted in a later release.
#
# Usage: scripts/install-user.sh --uninstall
#
# Only furikaerukoto's own files are removed; config, state and clips stay.

set -eu

APP_ID=fyi.yoroi.Furikaerukoto
UNIT=app-$APP_ID.service
DATA=${XDG_DATA_HOME:-$HOME/.local/share}
case $DATA in /*) ;; *) DATA=$HOME/.local/share ;; esac
BIN=$HOME/.local/bin

if [ "${1:-}" != --uninstall ] || [ $# -ne 1 ]; then
    echo "usage: $0 --uninstall" >&2
    echo "To install, build the Arch package: cd packaging/arch && makepkg -si" >&2
    exit 2
fi

systemctl --user disable --now "$UNIT" 2>/dev/null || true
rm -f "$DATA/systemd/user/$UNIT" \
    "$DATA/dbus-1/services/$APP_ID.service" \
    "$DATA/applications/$APP_ID.desktop" \
    "$DATA/icons/hicolor/scalable/apps/$APP_ID.svg" \
    "$BIN/furikaerukoto" "$BIN/furikaerukoto-daemon" "$BIN/furikaerukoto-ui"
systemctl --user daemon-reload
echo "removed the development install (config, state and clips are kept)"
