# 0013. A resident popup process shows the save popup

- **Status:** Accepted, amended by 0014 and 0026
- **Date:** 2026-12-14
- **Issue:** #70
- **Builds on:** 0001, 0008 (does not change the overlay mechanism)

## Context

ADR 0008 fixes how the save popup looks and is shown: a layer-shell
overlay (`SaveOverlay.qml`) at the top right of the active monitor, no
focus, nothing on compositors without layer-shell. It left open **which
process shows it on real saves**.

Facts that bear on it:

- Saves come from three sources: the global shortcut (inside the daemon),
  `furikaerukoto save`, and the window. All three end in the daemon, which
  emits `ClipSaved(path)` or `SaveFailed(reason)` (`docs/dbus.md`).
- The window (`furikaerukoto-ui`) is usually closed while gaming, which is
  exactly when the popup matters.
- The daemon has no Qt and should not get any (ADR 0001: it owns capture;
  a GUI crash must not take the buffer with it).
- The window already has a tested D-Bus follower (`watch.rs`, `follow.rs`)
  that never starts the daemon, and reads MP4 metadata from the clip folder
  (`scan.rs`, ADR 0009). `ClipSaved` carries only the path; length and size
  can be read from the file, which is complete once the signal is sent.
- Measured 2026-12-14 on the dev system (installed package at `48172f8`,
  KDE 6.8, `furikaerukoto-ui --demo-popup`): the process reaches its full
  size within 0.26 s of launch; **RSS 161 MB, PSS 65 MB** (most of the
  difference is Qt shared with Plasma). The overlay was kept loaded the
  whole time, so an idle host with the overlay unloaded is likely smaller;
  to be measured in the implementation.
- The desktop notification (#19) already reports every save and failure.
  Showing both on every save is redundant.

## Decision

### A resident popup process
- `furikaerukoto-ui --popup` runs without a window. It follows the daemon
  with `watch.rs` (never starting it), and on `ClipSaved` reads the clip's
  length and size from the file (`scan.rs`) and shows the overlay through
  `SaveNotice`; on `SaveFailed` it shows the failure variant. It keeps
  running when the daemon stops or restarts.
- It is the same binary as the window: one QML module, one set of fonts and
  resources. It loads the overlay only while a popup shows, to keep the idle
  footprint small.
- The window never shows the popup itself, so a save from the window gives
  one popup, not two.

### Started with the daemon
- New user unit `furikaerukoto-popup.service` (`ExecStart=… --popup`,
  `PartOf=` and `After=app-fyi.yoroi.Furikaerukoto.service`,
  `Requisite=graphical-session.target`, `Restart=on-failure`). The daemon's
  unit gets `Wants=furikaerukoto-popup.service`, so enabling or activating
  the daemon (including `furikaerukoto save` through D-Bus activation)
  brings the popup along, and stopping the daemon stops it.
- The unit is not named `app-<ID>`: the popup opens no portal, so it needs
  no app ID, and a second `app-fyi.yoroi.Furikaerukoto…` unit would make
  the portal's cgroup lookup ambiguous.

### Everything is event-driven
Nothing in this design polls. Every reaction has a trigger:

| What changes | Event |
|---|---|
| A save succeeds or fails | `ClipSaved` / `SaveFailed` signals (`watch.rs`) |
| The daemon comes or goes | `NameOwnerChanged` for `fyi.yoroi.Furikaerukoto` |
| `config.toml` changes | file-system event (`QFileSystemWatcher` on the config directory, so editors that replace the file are seen) |
| The popup can show or not | `NameOwnerChanged` for `fyi.yoroi.Furikaerukoto.Popup` (daemon side) |
| The popup goes away | the toast's own countdown, or the pointer leaving it |

The toast's countdown is a single deadline, not a poll.

### Turning it off
- `[popup] enabled = true` (default) in `config.toml`, parsed in
  `furikaerukoto-core` like `[notifications]`. The popup process reads it at
  start and again on every change event for the config file; the change
  applies at once, no restart.
- When it is off, the process stays running but idle: overlay unloaded, bus
  name released. When it is turned on again, it takes the name back.
- When the overlay cannot load (no `layer-shell-qt`, no layer-shell on the
  compositor), that cannot change at run time: the process logs why and
  exits with status 0, so systemd does not restart it.

### Notification as fallback
- While the popup is on and can show, it owns the bus name
  `fyi.yoroi.Furikaerukoto.Popup` (no interface on it; owning it is the
  signal). The daemon follows that name's `NameOwnerChanged` signal (one
  `NameHasOwner` at start for the initial state) and keeps a flag. While the
  name has an owner, it skips **save** notifications (saved or failed).
  `CaptureStopped` is always notified.
- So exactly one of the two reports each save: the popup on KDE, Hyprland
  and Sway, the notification on GNOME, with the popup off, or when the
  popup process is not running.

## Consequences

- The popup appears for saves from any source, also when the window has
  never been opened, with no start-up delay during a game.
- About 65 MB PSS stays resident for the session (less once the overlay is
  unloaded between popups; re-measured in #70). Because a config change
  applies by event, the process stays resident even with
  `[popup] enabled = false`; to free that memory, disable the unit
  (`systemctl --user mask furikaerukoto-popup.service`).
- The daemon gains no Qt and no knowledge of the UI binary, only a match
  rule on the popup's bus name and a flag; nothing extra runs in the save
  path. The new bus name is a
  private marker, not a public interface; it is documented in
  `docs/dbus.md`.
- If the popup process hangs while owning its name, saves are reported by
  neither; `Restart=on-failure` covers crashes, not hangs.
- The package installs one more unit; `docs/dbus.md` and the PKGBUILD
  change with it.

## Alternatives considered

- **The daemon starts a popup process on each save:** no resident cost, but
  each popup pays the Qt and QML start-up (about 0.3 s before it can map),
  the daemon must know the UI binary's path and spawn GUI processes, and
  fast repeated saves start several processes that stack their overlays.
  Rejected.
- **D-Bus-activated popup service the daemon calls (`Show(path)`), exiting
  when idle:** no cost between saves, but the daemon becomes a client of a
  UI service (reversing ADR 0001's direction), a new interface to version,
  and the first save after an idle period is late. Kept in reserve if the
  resident footprint turns out to matter.
- **The window stays resident (hide on close, single instance) and hosts
  the popup:** one Qt process instead of two, but the full window's memory
  stays resident and closing the window changes meaning. Worth revisiting
  with a tray icon; too large a change for #70.
- **The daemon shows the popup itself:** puts Qt into the capture process.
  Rejected (ADR 0001).
- **Popup and notification both on every save:** no daemon change, but two
  reports for one event. Rejected.
- **Daemon asks `NameHasOwner` before each save notification:** simpler, but
  a query per event instead of following the name's own signal. Rejected:
  everything is event-driven.
- **Config read only at start (restart to apply):** lets a disabled popup
  exit and free its memory, but a setting that silently needs a restart is
  worse than a few idle MB. Rejected.
