# 0014. One app in the tray; recording follows it

- **Status:** Accepted, amended by 0015, 0016, 0018, 0029 and 0032
- **Date:** 2026-12-14
- **Issue:** #80
- **Amends:** 0001 (process model), 0006 (capture at launch), 0010 (what
  the install hook says), 0013 (popup process)

## Context

Today the daemon is a systemd user unit that users enable at login. Capture
starts when it launches and stops only with the unit (ADR 0006). The popup
process (ADR 0013) runs next to it, and the window is a third process.

Measured 2026-12-14 on the installed package (`48172f8`, KDE 6.8, default
config: 60 s at 40 Mbps):

| Process | RSS | Anon |
|---|---|---|
| `furikaerukoto-daemon`, recording | 458 MB | 371 MB |
| `furikaerukoto-ui --popup` | 160 MB | 37 MB |

The 371 MB is the replay buffer (cap 378 MB at these settings). It and KDE's
"Screen casting" indicator are there for the whole session, whether or not
the user wants a replay right now. Nothing short of
`systemctl --user stop` turns them off.

Daniel decided on 2026-12-14:

- Recording follows the app: while furikaerukoto runs, it records; quitting
  it stops recording and frees the buffer. The app can pause recording.
- furikaerukoto lives in the tray and can start with the desktop. Clicking
  the tray icon opens the full window.
- There is **one app, named furikaerukoto**: no separate "tray app",
  "popup" or "daemon" that the user has to know about or manage.

Not wanted: recording only while the window is open. The window is closed
while gaming, which is exactly when the hotkey must have a buffer.

## Decision

### One user-facing app
- `furikaerukoto-ui` is the app. Started without arguments it shows a tray
  icon and the window. With `--background` (used by autostart) it shows
  only the tray icon. The user-facing name everywhere (tray tooltip, menu
  entry, window title, notifications, autostart entry) is **furikaerukoto**.
- The app is single-instance. It owns the bus name
  `fyi.yoroi.Furikaerukoto.App` with a one-method interface
  `fyi.yoroi.Furikaerukoto.App1.Activate()` that shows and raises the
  window. A second launch calls `Activate()` on the running instance and
  exits. (`org.freedesktop.Application` / `DBusActivatable` is not usable:
  it requires the bus name to equal the app ID, which the daemon owns.)
- The daemon stays a separate process with no Qt (ADR 0001): a GUI crash
  must not run arbitrary code in the capture process, and capture stays
  scriptable through the CLI. It is an implementation detail; the user
  never starts, enables or names it.

### The app hosts the popup (replaces ADR 0013's popup process)
- The save popup, its config handling and the notification fallback of
  ADR 0013 move into the app process unchanged, except that the marker name
  `fyi.yoroi.Furikaerukoto.Popup` is still owned only while the popup is on
  and can show. `furikaerukoto-ui --popup` and
  `furikaerukoto-popup.service` go away.

### Window lifecycle
- Left click on the tray icon toggles the window. Closing the window returns
  to the tray; it does not quit.
- Closing the window **destroys** it (the root QML is loaded through a
  `Loader`/component that is dropped on close), so the window's scene graph,
  thumbnails and textures are freed. Some memory stays (QML type cache, Qt
  libraries); the idle target is re-measured in the implementation and
  reported. If an idle app turns out much larger than the popup process
  today (37 MB anon), we revisit with a window in its own process.
- **Quit** (tray menu, and a menu entry in the window) is the only way to
  end the app.

### Tray menu
Status line (`Recording · 58 s`, `Paused`, or the error), Pause/Resume
recording, Save clip, Open furikaerukoto, Quit.

### Recording follows the app (amends ADR 0006)
- New compatible methods on `fyi.yoroi.Furikaerukoto1`: `Start()` and
  `Stop()`.
  - `Stop()` ends the pipelines, closes the ScreenCast session (the screen
    casting indicator goes away) and drops the buffer. `State` → `idle`.
  - `Start()` opens a new ScreenCast session with the stored restore token
    (no picker while the permission stands) and starts capture. It is also
    the retry after `error` that ADR 0006 deferred to it. In `starting` or
    `recording` it does nothing, so activation through `Start()` (below)
    starts capture once.
  - The GlobalShortcuts session stays bound while stopped; a press then
    fails with `NotRecording`, which the popup reports.
- The daemon still starts capture at launch (ADR 0006), so `furikaerukoto
  save`-activated and `systemctl`-started daemons behave as before.
- After `Stop()` the daemon must return the buffer's memory to the OS, not
  only to the allocator. If glibc keeps it, the daemon calls `malloc_trim(0)`
  after dropping the buffer. Measured in the implementation.

### Lifetimes
- The app starts the daemon by D-Bus activation (calling `Start()` without
  `NO_AUTO_START`), so the daemon still runs in
  `app-fyi.yoroi.Furikaerukoto.service` (ADR 0005).
- The daemon follows `NameOwnerChanged` for `fyi.yoroi.Furikaerukoto.App`.
  When that name **had** an owner and loses it (Quit or a crash of the app),
  the daemon stops capture and exits with status 0, so systemd does not
  restart it. A daemon that never saw the app (CLI-only, `systemctl`) keeps
  today's behaviour.
- Pause is not remembered across app restarts: starting furikaerukoto means
  recording.

### Autostart
- The daemon unit is no longer enabled at login; its `[Install]` section is
  removed, and `furikaerukoto.install` stops telling users to enable it.
- A window setting "Start with the desktop" writes or removes
  `~/.config/autostart/fyi.yoroi.Furikaerukoto.desktop`
  (`Exec=… --background`). Plasma lists it on its Autostart page, where it
  can also be turned off. The package installs nothing to
  `/etc/xdg/autostart`: that would turn it on for every user.

### Tray icon technology: spike first
- Preferred: Qt's `Qt.labs.platform` `SystemTrayIcon` (StatusNotifierItem
  over D-Bus), no new dependency. Unknown: whether it works under
  `QGuiApplication` on Plasma 6 without QtWidgets.
- Fallback: the `ksni` crate (pure Rust StatusNotifierItem on zbus), added
  through `docs/dependencies.md`.
- A time-boxed spike decides; GNOME without the AppIndicator extension has
  no tray at all, and there the window is the only surface.

## Consequences

- Memory and the screen casting indicator are tied to something the user
  can see and quit. Paused or quit, the buffer's ~370 MB is gone.
- One resident GUI process instead of two (popup + window); the user deals
  with one name.
- Users who enabled the daemon unit (ADR 0010's hook) keep a daemon that
  starts at login without the app. The upgrade hook tells them to
  `systemctl --user disable` it and turn on "Start with the desktop" instead.
- The daemon gains `Start`/`Stop`, a watch on a second bus name and an exit
  path; the app gains a tray, a single-instance name and window
  creation/destruction. `docs/dbus.md`, the PKGBUILD and the install hook
  change.
- A hang in the app (name still owned) keeps the daemon recording; a crash
  stops it.
- On desktops without a tray the app is only usable through its window;
  closing it then leaves an invisible app. Until we detect a missing tray
  (`isSystemTrayAvailable`), closing the window quits when no tray is
  available.

## Alternatives considered

- **Recording only while the window is open:** the hotkey has nothing to
  save during games. Rejected.
- **Recording off by default, armed from the tray:** less memory by default,
  but the user must remember to arm it before every game. Not chosen;
  automatic arming can come with game detection (#24).
- **Window in its own process, started from the tray:** frees all window
  memory on close for certain, but means two app processes the user can see
  and two names. Kept in reserve if destroying the window frees too little.
- **Daemon `PartOf=` an app unit:** ties lifetimes through systemd, but
  needs the app to run as a unit; the XDG autostart and menu launches don't.
  The bus name watch works however the app was started. Rejected.
- **Separate tray process next to the window:** what Daniel asked not to do.
  Rejected.
