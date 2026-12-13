# Applied by install-user.sh to the installed .desktop entry when the UI
# could not be built: Exec must still name an installed program, or the
# portal rejects the app ID (ADR 0005). The entry is hidden then.
/^Exec=/s#/furikaerukoto-ui"$#/furikaerukoto-daemon"#
/^StartupNotify=/d
/^\[Desktop Entry\]$/a NoDisplay=true
