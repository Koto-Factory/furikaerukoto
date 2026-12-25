# 0006. Capture starts at launch

- **Status:** Accepted, amended by 0014 and 0019 (proposed)
- **Date:** 2026-12-13
- **Issue:** #48
- **Amends:** 0001

## Context

ADR 0001 sketched `Start()` and `Stop()` methods to arm and disarm capture,
with their v0.1 scope "TBD, see #12". #12 (the CLI) left them out, and the
D-Bus interface (`docs/dbus.md`) has neither. The daemon still needs a rule
for when capture begins before #48 can wire the real recorder in.

The product goal is a replay buffer that "runs continuously" (#9). With
systemd (#18) starting the daemon at login, the daemon's lifetime is already
the natural on/off switch.

## Decision

### Capture follows the daemon's lifetime
- The daemon starts capture right after it owns its bus name: `State` goes
  `idle` → `starting` → `recording`.
- Stopping the daemon (`systemctl --user stop`, or killing it) stops capture.
  There is no other way to stop it in v0.1.
- `Start()` and `Stop()` are **not** part of `fyi.yoroi.Furikaerukoto1` in
  v0.1. They can be added later as a compatible addition to the interface.

### Failures leave the daemon running in `error`
- If starting fails (portal `Register` fails, the user cancels the picker,
  the pipeline cannot be built) or capture fails later, `State` becomes
  `error` with the reason in `LastError`. The daemon keeps running and keeps
  serving D-Bus, so `furikaerukoto status` and the UI can show why.
- The daemon does **not** retry on its own: a retry could show the portal
  picker again and again. Recovery is restarting the daemon. An automatic or
  requested retry belongs with a later `Start()`.
- `Save` in `error` fails with `NotRecording`, as today.

### Only `Save` activates the daemon
- Because launching the daemon now starts recording (and may show the portal
  picker), read-only clients must not launch it by accident. `furikaerukoto
  status` and the UI's property reads use the `NO_AUTO_START` flag; a missing
  daemon is reported as not running.
- `furikaerukoto save` keeps D-Bus activation (ADR 0001), so a save with no
  daemon starts it. That save still fails with `NotRecording`, because the
  buffer is empty; the next one works.

## Consequences

- No new D-Bus members; #48 only replaces `IdleRecorder`.
- On every daemon start the portal shows the screen picker, until restore
  tokens are stored and reused (#14). With #18 that means a dialog at every
  login until #14 lands.
- The buffer uses its configured memory from the moment the daemon starts,
  and KDE's screen-sharing indicator is on for the whole session.
- A user who cancels the picker gets a daemon in `error` until they restart
  it. `LastError` must say that a restart is the way out.
- `furikaerukoto status` changes: it currently allows activation (#12). It
  gets `NO_AUTO_START` in #48.

## Alternatives considered

- **`Start()` / `Stop()` in v0.1:** gives pause without killing the daemon,
  but adds interface, state handling and a client for each method before
  anything records. Deferred, not rejected.
- **Exit on capture failure and let systemd restart:** `Restart=on-failure`
  would show the picker again after every cancel, and the reason would be in
  the journal instead of on D-Bus. Rejected.
- **Retry with back-off inside the daemon:** same picker loop. Rejected for
  v0.1.
