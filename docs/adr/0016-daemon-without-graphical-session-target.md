# 0016. The daemon unit requires a Wayland display, not `graphical-session.target`

- **Status:** Proposed
- **Date:** 2026-12-20
- **Issue:** #90
- **Amends:** 0005 ("The unit name stays as in 0001": how the unit is gated)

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

`Requisite=` was added in v0.1 (`docs/handover-v0.1.md`) for this reason:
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
    An X11-only
    session has no `WAYLAND_DISPLAY` and is refused, as today.
- Keep `PartOf=graphical-session.target` and
  `After=graphical-session.target …`. Where the target exists, logout still
  stops the daemon and ordering still holds. Where it does not, they are
  no-ops. Without the target, the daemon still ends with the app at logout
  (ADR 0014's watch on `fyi.yoroi.Furikaerukoto.App`).
- `[Install] WantedBy=` is left as it is. ADR 0014 already removes the
  `[Install]` section, and that lands with #84.

### The app says why activation failed
- When `Start()` fails because the daemon could not be activated, the tray
  status line and tooltip show a short reason instead of `Not running`, for
  example `Cannot start: no Wayland session`. Mapping the error is UI
  code, not part of this decision. The exact error a skipped activation
  returns through dbus-broker is measured in the implementation.

## Consequences

- furikaerukoto records on desktops that never start
  `graphical-session.target`, as long as they import `WAYLAND_DISPLAY`.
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
- To verify in the implementation, and correct here if wrong:
  - whether a condition-skipped start counts toward `StartLimitBurst=3`,
    since the app retries `Start()` on Resume;
  - what error the app gets from a skipped D-Bus activation.
- `crates/daemon/tests/install_files.rs` changes: it asserts the condition
  instead of `Requisite=`. `docs/handover-v0.1.md`'s note on the unit is
  history and stays. `docs/dbus.md` and the unit's comments say how
  activation is gated.

## Alternatives considered

- **Keep `Requisite=` and only explain the failure in the tray:** smallest
  change, but furikaerukoto stays unusable on such desktops. Rejected.
- **Shell `ExecCondition=` checking the Wayland socket:** catches stale
  variables too, but runs a process on every activation, is harder to test,
  and every check is a start attempt that may count toward the start
  limit. Kept in reserve, see Consequences.
- **A logind check in the daemon (`--check-session`):** asks logind for an
  active `wayland` session of the user, the most exact test. It needs new
  code in the daemon and an `ExecCondition=` (the same start-limit
  question), for a gain only in the stale case. Kept in reserve.
- **The app spawns the daemon itself when activation fails:** `Register`
  would still give the right app ID (ADR 0005), but the daemon would run in
  the app's scope with no `Restart=`, start limit or supervision, and
  ADR 0005 says the UI never forks the daemon. Rejected.
- **Drop the gate entirely:** an SSH `furikaerukoto save` with no session
  would always start a daemon that fails at the portal. Rejected.
