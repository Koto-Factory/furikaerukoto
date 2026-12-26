# 0016. The daemon unit requires a Wayland display; the app starts the daemon when systemd cannot

- **Status:** Proposed; amended by 0032 (proposed)
- **Date:** 2026-12-20
- **Issue:** #90
- **Amends:** 0005 (unit gating; "the UI never forks the daemon"), 0014 ("Lifetimes")

## Context

The daemon runs as `app-fyi.yoroi.Furikaerukoto.service` (ADR 0005). The app
starts it by D-Bus activation through `Start()` (ADR 0014). The unit has:

```ini
PartOf=graphical-session.target
Requisite=graphical-session.target
After=graphical-session.target pipewire.service xdg-desktop-portal.service
[Install]
WantedBy=graphical-session.target
```

`Requisite=` was added in v0.1 (`docs/handover-v0.1.md`, since removed; see the
git history) for this reason:
activation from SSH or a TTY must fail. It must not leave a daemon stuck in
`error` that the later graphical login won't restart.

The #83 desktop check (PR #89) found that Cutefish never starts
`graphical-session.target`. Every activation fails with "Dependency failed",
so furikaerukoto cannot record there at all. The tray shows `Not running`.

Measured on 2026-12-20 in a Cutefish Wayland session on the dev system
(systemd 262, dbus-broker):

- `graphical-session.target` is `inactive`. It has `RefuseManualStart=yes`,
  so neither we nor the user can start it.
- The user manager's environment (`systemctl --user show-environment`) has
  `WAYLAND_DISPLAY=cutefish-0`, `DISPLAY=:1`, `XDG_SESSION_TYPE=wayland` and
  `XDG_CURRENT_DESKTOP=Cutefish`. The socket
  `$XDG_RUNTIME_DIR/cutefish-0` exists. Cutefish imports its session
  variables, which portals need anyway, but does not start the target.
- logind shows the session as `Type=wayland`, `Active=yes`. The session
  from the morning login is still listed, `State=closing`. That is how the
  user manager, and with it the old `xdg-desktop-portal`, outlived the
  logout that #90 describes.
- `ConditionEnvironment=WAYLAND_DISPLAY` on a transient unit
  (`systemd-run --user -p ConditionEnvironment=…`) **sees the imported
  variable**: the unit ran. For a variable that is not set, the unit was
  skipped and its command never ran. So the condition reads the environment
  that `import-environment` fills, not only what the manager got from PAM.

ADR 0014 changed one thing the `Requisite=` reasoning relied on. A daemon in
`error` is no longer stuck: `Start()` is the retry after `error`, and the app
calls it on every launch. A daemon that an SSH `furikaerukoto save`
activated and that failed gets restarted by the first graphical launch of
the app.

Daniel decided on 2026-12-20: systemd starts the daemon by default where it
can. Where it can't, the app starts the daemon itself and warns about it.

Measured on 2026-12-20 with throw-away units on Cutefish (dbus-broker),
calling a name whose activation fails:

| Unit | Error the caller gets |
|---|---|
| `Requisite=graphical-session.target` | `org.freedesktop.DBus.Error.NameHasNoOwner`: *Could not activate remote peer '…': startup job failed* |
| `ConditionEnvironment=` unmet | same name: *… unit failed*; the journal says *skipped, unmet condition check* |

Five condition-skipped starts in a row with `StartLimitBurst=3` left the
unit `inactive (dead)`, not `start-limit-hit`: skipped starts do not count
toward the limit.

## Decision

### Gate the unit on a Wayland display in the user manager
- Replace `Requisite=graphical-session.target` with
  `ConditionEnvironment=WAYLAND_DISPLAY`.
  - With no Wayland session, activation is **skipped** cleanly: the
    daemon never runs and the unit does not end up `failed`. That keeps
    the intent of `Requisite=`.
  - It works on any desktop that imports `WAYLAND_DISPLAY` into the user
    manager, whether or not it starts `graphical-session.target`. Cutefish
    does (measured above). Plasma is expected to, and #90's Plasma check
    confirms it before this ADR is accepted.
  - Only Wayland, as the project is (`docs/initial-brief.md`: "No X11").
    An X11-only session has no `WAYLAND_DISPLAY` and is refused, as today.
- Keep `PartOf=graphical-session.target` and
  `After=graphical-session.target …`. Where the target exists, logout still
  stops the daemon and ordering still holds. Where it does not, they are
  no-ops. Without the target, the daemon still ends with the app at logout
  (ADR 0014's watch on `fyi.yoroi.Furikaerukoto.App`).
- `[Install] WantedBy=` is left as it is. ADR 0014 already removes the
  `[Install]` section, and that lands with #84.

### The app starts the daemon itself when activation fails (amends 0005, 0014)
- The app still starts the daemon through D-Bus activation first
  (`Start()`, ADR 0014).
- If `Start()` fails with an **activation** error (`ServiceUnknown`,
  `Spawn.*` from the reference `dbus-daemon`, or dbus-broker's
  `NameHasNoOwner` whose message starts with *Could not activate remote
  peer*), the app runs `furikaerukoto-daemon` itself. Errors that the
  daemon returned are not activation errors, and they never lead to a
  spawn.
  - The program is the `furikaerukoto-daemon` next to the app's own
    executable, so the installed pair always matches.
  - The daemon gets the app's environment, which has the session's
    `WAYLAND_DISPLAY`. Its app ID comes from `Register` (ADR 0005, run S1),
    not from the cgroup, so portal permissions and the shortcut still land
    under `fyi.yoroi.Furikaerukoto`.
  - The app waits up to 10 s for the daemon to own its bus name. The daemon
    starts capture at launch (ADR 0006), so no second `Start()` is needed.
    If the child exits first or the time runs out, starting failed.
  - The app reaps the child. It never restarts it: a crash shows as
    `Not running`, and Resume runs the same path again (activation first).
- This replaces ADR 0005's "The CLI and UI never fork the daemon" for the
  app. The CLI still never forks: `furikaerukoto save` without a
  startable daemon fails as before.

### The app warns when systemd did not start the daemon
- While a daemon the app started itself runs, the tray menu shows a
  warning line under the status line and the tooltip repeats it:
  `Running without systemd: <reason>`. The reason is a short form of the
  activation error (for example `graphical-session.target is not active`,
  `the systemd unit was skipped (no WAYLAND_DISPLAY)`), and the full error
  goes to the app's log.
- If the app's own start fails too, the status line says
  `Cannot start: <reason>` instead of `Not running`.

## Consequences

- furikaerukoto records on desktops that never start
  `graphical-session.target`. Where `WAYLAND_DISPLAY` is imported (Cutefish),
  systemd starts it as usual. Where it isn't, the app starts it, with a
  warning.
- A daemon the app started runs in the app's scope: no `Restart=` and no
  start limit, and `systemctl --user` doesn't see it. Its log goes where
  the app's goes. It still stops with the app (ADR 0014's watch on the
  app's bus name), so it never outlives it.
- A **stale** `WAYLAND_DISPLAY` passes the condition. This happens when a
  session ends while the user manager stays alive, as in #90. An SSH
  activation then starts a daemon whose portal call fails, so it sits in
  `error`. The next app launch recovers it through `Start()` (ADR 0014), so
  this is the case `Requisite=` guarded against, now bounded. Checking the
  socket as well (`$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`) would need a shell
  `ExecCondition=`, because `ConditionPathExists=` does not expand
  environment variables. It is not done until the case is seen to matter.
- The stale *portal* from #90 is not fixed by the unit. The portal is
  systemd's and the desktop's, not ours. The daemon's `LastError` points
  to it instead (part of #90, not an architectural decision).
- Recognising dbus-broker's activation errors depends on its wording
  (*Could not activate remote peer*), since it reuses `NameHasNoOwner`. A
  miss means no fallback, never a wrong spawn: the tray then shows
  `Cannot start: …` with the raw message.
- `crates/daemon/tests/install_files.rs` changes: it asserts the condition
  instead of `Requisite=`. `docs/handover-v0.1.md`'s note on the unit is
  history and stays. `docs/dbus.md` and the unit's comments say how
  activation is gated and when the app starts the daemon.

## Alternatives considered

- **Keep `Requisite=` and only explain the failure in the tray:** smallest
  change, but furikaerukoto stays unusable on such desktops. Rejected.
- **Warn only, never spawn:** keeps every daemon under systemd, but a
  desktop that imports nothing still can't record. Not chosen (Daniel,
  2026-12-20).
- **Spawn through `systemd-run --user` with the app's `WAYLAND_DISPLAY`:**
  keeps supervision, but the transient unit can't be named
  `app-fyi.yoroi.Furikaerukoto.service` while that unit exists. It also
  depends on the same user manager whose environment was the problem.
  Kept in reserve.
- **Shell `ExecCondition=` checking the Wayland socket:** catches stale
  variables too, but runs a process on every activation and is harder to
  test. Kept in reserve, see Consequences.
- **A logind check in the daemon (`--check-session`):** asks logind for an
  active `wayland` session of the user, the most exact test. It needs new
  code in the daemon and an `ExecCondition=`, for a gain only in the stale
  case. Kept in reserve.
- **Drop the gate entirely:** an SSH `furikaerukoto save` with no session
  would always start a daemon that fails at the portal. Rejected.
