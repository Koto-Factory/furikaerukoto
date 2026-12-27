# 0010. Arch package and install layout

- **Status:** Accepted, amended by 0014
- **Date:** 2026-12-14
- **Issue:** #28

## Context

`scripts/install-user.sh` (#18) builds release binaries and copies them and
four data files into `~/.local`, filling in `@bindir@` with sed. It has grown
special cases: an optional UI with a rewritten, hidden `.desktop` entry
(`scripts/desktop-without-ui.sed`), Exec checks, path character checks. It
also enables the user unit, has no version tracking, and nothing but the
script itself can uninstall it.

The project only targets Arch (and CachyOS) for now. The repository is
private, so an AUR package cannot fetch the source yet. ADR 0005 already
requires that packages install the `.desktop` file to `/usr/share/applications`.

## Decision

### A local PKGBUILD replaces the script
- `packaging/arch/PKGBUILD` builds the package `furikaerukoto-git` from the
  checkout it lives in: `prepare()` exports the committed `HEAD` with
  `git archive`, so uncommitted changes never end up in a package. `pkgver`
  comes from `git describe` (`0.1.0.r<N>.g<hash>`).
- Install with `makepkg -si` in `packaging/arch`. Moving to the AUR
  (a `git+https` source and a `.SRCINFO`) waits until the repository is public.

### Everything system-wide, `@bindir@` = `/usr/bin`

| File | Path |
|---|---|
| `furikaerukoto`, `furikaerukoto-daemon`, `furikaerukoto-ui` | `/usr/bin/` |
| `app-fyi.yoroi.Furikaerukoto.service` | `/usr/lib/systemd/user/` |
| `fyi.yoroi.Furikaerukoto.service` (D-Bus activation) | `/usr/share/dbus-1/services/` |
| `fyi.yoroi.Furikaerukoto.desktop` | `/usr/share/applications/` |
| `fyi.yoroi.Furikaerukoto.svg` | `/usr/share/icons/hicolor/scalable/apps/` |
| `OFL.txt` (bundled fonts) | `/usr/share/licenses/furikaerukoto-git/` |

### The UI is always built
- The package depends on Qt 6, so the "no UI" variant and
  `desktop-without-ui.sed` go away. `layer-shell-qt` stays an optional
  dependency: without it there is no save popup, only the notification.

### The package does not enable the unit
- Starting the daemon starts recording and may open the screen picker, so it
  must not happen as a side effect of `pacman`. A package cannot enable a user
  unit for one user either; `systemctl --global enable` would enable it for
  every user on the machine. The install hook prints the command:
  `systemctl --user enable --now app-fyi.yoroi.Furikaerukoto.service`.
- After an upgrade the hook reminds that a running daemon keeps the old build
  until it is restarted.

### Migration from the script
- Files under `~/.local/share` take precedence over `/usr` for systemd user
  units, D-Bus services and `.desktop` files, and `~/.local/bin` usually comes
  first in `PATH`. A leftover development install would silently shadow the
  package. `scripts/install-user.sh` keeps only `--uninstall` for this one
  migration and is deleted in a later PR.

## Consequences

- Install, upgrade and removal go through pacman; `pacman -Qo` names the
  owner of every file.
- Only the committed state can be packaged; testing a change means
  committing it first (any branch).
- The PKGBUILD reads `$startdir`, so it cannot be built in a clean chroot
  (`makechrootpkg`) or by an AUR helper, and `namcap` reports
  *File referenced in $startdir*; CI accepts exactly that finding. A
  `git+file://` source would avoid it, but cloning a worktree's path yields
  the main repository's `HEAD`, not the worktree's branch. The AUR move
  replaces both with a `git+https` source.
- No per-user install without root any more. Development runs keep using
  `cargo run` and the dev `.desktop` entry in `docs/dbus.md`.
- Other distributions need their own packaging; the data files and their
  `@bindir@` placeholder stay distribution-neutral.
