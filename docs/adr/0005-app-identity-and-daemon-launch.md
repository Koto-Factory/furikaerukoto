# 0005. App identity and daemon launch

- **Status:** Accepted, amended by 0016
- **Date:** 2026-12-13
- **Issue:** #34
- **Amends:** 0001

## Context

ADR 0001 gives the daemon the app ID `fyi.yoroi.Furikaerukoto` through two
mechanisms: a unit named `app-fyi.yoroi.Furikaerukoto.service`, and
`org.freedesktop.host.portal.Registry.Register` "when the portal offers it".
It left open which of the two KDE honours.

Spike #6 found that without either, the portal takes the app ID from the
launching process's cgroup (the prototype's shortcut landed under
`[com.anthropic.Claude]`), and that `Register` fails with *App info not found*
when no `.desktop` file is installed.

A follow-up check (#34, 2026-12-13) ran the spike binary in five set-ups on
the dev system (xdg-desktop-portal 1.22.1, xdg-desktop-portal-kde 6.8.4). The
app ID was read from the portal permission store (`screencast` table: restore
token → app ID) and from the section the shortcut landed in, in
`kglobalshortcutsrc`. Each run reused the previous run's restore token, so "no
dialog" means the portal saw the same app ID.

| Run | Started from | `.desktop` installed | `Register` | Result |
|---|---|---|---|---|
| S1 | Claude desktop's scope | yes | yes | Register OK; dialog (new ID); token → `fyi.yoroi.Furikaerukoto`; shortcut in `[fyi.yoroi.Furikaerukoto]` |
| S2 | `app-fyi.yoroi.Furikaerukoto.service` | yes | no | S1 token restored in 5 ms, no dialog; same shortcut section |
| S3 | same unit | yes | yes | no conflict; restored in 5 ms |
| S4 | same unit | **no** | no | app ID **empty**: dialog, token stored under `''`, GlobalShortcuts refused: *An app id is required* |
| S0 | Claude desktop's scope | no | no | control: the `fyi.yoroi…` token was rejected (dialog); new token → `com.anthropic.Claude` |

Findings:

1. Both mechanisms work on KDE, and each one **requires the installed
   `.desktop` file**. The unit name alone yields an empty app ID.
2. `Register` overrides the cgroup: a process inside another app's scope
   becomes `fyi.yoroi.Furikaerukoto` (S1). Registering inside the correctly
   named unit is harmless (S3).
3. Restore tokens are bound to the app ID (S0), so a misattributed run
   silently creates permissions for the wrong app instead of failing.
4. With an empty app ID, ScreenCast still works, but its permission goes into
   a shared `''` bucket that every unidentified host app maps to, and
   GlobalShortcuts refuses outright.
5. KDE returned the same restore token on every restore (spike #6); ADR 0001
   calls tokens single-use.

Not covered: restore after reboot (#14), other desktops' portals, and portal
versions older than 1.22.

## Decision

### The `.desktop` file is part of the install
- `fyi.yoroi.Furikaerukoto.desktop` is a required install artifact of the
  daemon, not just of the UI. Packages install it to
  `/usr/share/applications`; development installs it to
  `~/.local/share/applications` with a documented command.

### Register is mandatory, and its failure is fatal for portals
- Before any other portal call, on the same D-Bus connection, the daemon calls
  `Registry.Register("fyi.yoroi.Furikaerukoto")`. This replaces 0001's "when
  the portal offers it".
- If `Register` fails (interface missing, *App info not found*, anything
  else), the daemon opens **no** portal session. It sets `State = error` and
  `LastError` to a message naming the cause (for example, the missing
  `.desktop` file). It never falls back to the launcher's or the empty app ID,
  because that would silently store permissions and shortcuts under the wrong
  app.

### The unit name stays as in 0001
- In production the daemon runs as the user unit
  `app-fyi.yoroi.Furikaerukoto.service` (#18), started by systemd or D-Bus
  activation (`SystemdService=`). The CLI and UI never fork the daemon.
- Correct naming is kept as a second line of defence; the app ID itself comes
  from `Register`.

### Development runs
- Because `Register` overrides the cgroup, `cargo run` from a terminal, IDE or
  Claude desktop gets the right app ID once the `.desktop` file is installed.
  No `systemd-run` wrapper is needed. (The single-instance rule of 0001 still
  applies: stop the installed daemon first.)

### Restore tokens
- 0001's rule stays: store whatever token the portal returns after every
  successful start. Its wording changes from "single-use" to "**may** be
  single-use": KDE reuses the token, other portals may not.

## Consequences

- Portal attribution no longer depends on how the daemon was launched.
- A broken install fails loudly, with a clear error, instead of creating stray
  permissions under another app or the shared `''` bucket.
- The minimum xdg-desktop-portal version is now the first one with
  `org.freedesktop.host.portal.Registry`. It is recorded in
  `docs/dependencies.md` with the daemon's portal story.
- Developers must install the `.desktop` file once before the daemon can
  capture. This needs a documented step (and an error message that says so).
- The Flatpak route that 0001 kept in reserve is not needed for KDE.
- Still unverified: restore after reboot (#14) and non-KDE portals.

## Alternatives considered

- **Unit name only, no `Register`:** works in production, but every run
  outside the unit (IDE, terminal, tests on a desktop) is misattributed
  without any error. Rejected.
- **`Register` best-effort, continue on failure (0001 as written):** the
  failure case is exactly the one where attribution is wrong, so continuing
  defeats the purpose. Rejected.
- **Flatpak:** gives a reliable app ID, but means a different packaging and
  runtime model than AUR-first (#28) for a problem that `Register` solves.
  Rejected for now.
