# 0001. Process split and IPC

- **Status:** Accepted, amended by 0005, 0006, 0009 and 0014
- **Date:** 2026-12-13
- **Issue:** #3

## Context

The replay buffer must run all the time, with or without a window open, and
survive UI crashes. Screen capture and global shortcuts go through
xdg-desktop-portal, which ties consent (restore tokens) and shortcuts to an
**app ID**. A non-Flatpak process only has an app ID if the portal can derive
one. Without it, restore tokens and GlobalShortcuts either fail or are not
remembered, and the "never ask again" goal breaks.

## Decision

### Processes
- **Daemon** (`furikaerukoto-daemon`): the only process that talks to portals
  and PipeWire. It owns the ScreenCast and GlobalShortcuts portal sessions, the
  GStreamer pipelines, the ring buffer, and the D-Bus service. Runs as a
  systemd user service.
- **CLI** (`furikaerukoto`) and **UI** (`furikaerukoto-ui`): thin D-Bus
  clients. They never open portals, pipelines or clip files for writing.

### IPC
- Session bus, well-known name **`fyi.yoroi.Furikaerukoto`**.
- Object path `/fyi/yoroi/Furikaerukoto`, interface
  `fyi.yoroi.Furikaerukoto1` (major version in the name; breaking changes get a
  new interface).
- Owning the name is the single-instance guarantee: a second daemon that fails
  to acquire it exits with an error.
- Implemented with `zbus` (added with its story, via `docs/dependencies.md`).

API sketch (refined in the stories):

| Kind | Member | Notes |
|---|---|---|
| Method | `Save() → s path` | Remux the current buffer to a clip; returns its path |
| Method | `Start()`, `Stop()` | Arm or disarm capture (scope of v0.1 TBD, see #12) |
| Property | `State: s` | `idle`, `starting`, `recording`, `error` |
| Property | `BufferedSeconds: d`, `BufferedBytes: t` | Live buffer fill |
| Property | `LastError: s` | Empty when healthy |
| Signal | `ClipSaved(s path)` | After the file is renamed into place |
| Signal | `SaveFailed(s reason)` | |

Properties emit `PropertiesChanged`, so the UI needs no polling.

### App ID and systemd
- App ID: `fyi.yoroi.Furikaerukoto`, matching the bus name and a
  `fyi.yoroi.Furikaerukoto.desktop` file.
- Unit file named `app-fyi.yoroi.Furikaerukoto.service`, following the systemd
  application naming convention the portal uses to derive a host app's ID from
  its cgroup.
- When the portal offers the host `Registry` interface
  (`org.freedesktop.host.portal.Registry`), the daemon also calls
  `Register("fyi.yoroi.Furikaerukoto")` before opening any portal session.
- D-Bus activation file with `SystemdService=` so `furikaerukoto save` can
  start the daemon if it isn't running.
- **To verify in the spike (#6):** which of the two mechanisms KDE's portal
  actually honours for restore tokens and GlobalShortcuts.

### Restore tokens
- `persist_mode = 2` (persistent until revoked).
- A restore token is **single-use**: every successful `Start` returns a new
  token. The daemon writes it atomically (temp file + rename, mode 0600) to
  `$XDG_STATE_HOME/furikaerukoto/screencast-token` immediately after each start.
- Missing or rejected token → the portal shows the picker once and the new
  token is stored.

## Consequences

- The buffer survives UI restarts and runs headless.
- CLI and UI stay small and easy to test against a mock D-Bus service.
- Every UI feature needs a D-Bus API first (since 0009: every feature that
  needs the daemon's state or actions); the interface becomes a public
  contract that needs versioning.
- App ID derivation is fragile across portal versions and desktops; if KDE
  ignores both mechanisms, we need a new ADR (for example, shipping as a
  Flatpak).
- The daemon is a single point of failure: systemd `Restart=on-failure` covers
  crashes, but the buffer contents are lost.

## Alternatives considered

- **Single process (UI owns capture):** closing or crashing the UI kills the
  buffer; no headless mode. Rejected.
- **Unix socket or varlink:** no activation, no introspection, no desktop
  tooling (`busctl`, `qdbus`). Rejected.
