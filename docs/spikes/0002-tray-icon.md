# Spike 0002: tray icon from the Qt Quick app

- **Issue:** #81
- **Date:** 2026-12-14
- **Branch:** `spike/tray-icon` (prototype in `spike/tray-icon/` and a
  `FURIKAERUKOTO_SPIKE_TRAY` mode in `crates/ui`, never merged)
- **Dev system:** KDE Plasma 6.8.4 (Wayland), plasma-integration 6.8.4,
  Qt 6.12.1, KStatusNotifierItem 6.33.0, Mesa 26.3.2, RX 7600 XT.

## Question

How does furikaerukoto show a tray icon (StatusNotifierItem) on Plasma 6 from
the existing cxx-qt `QGuiApplication`, with no or one small new dependency?
ADR 0014 also assumes that closing the window inside the app frees most of
its memory. This spike measured that too.

## Answer

1. **`Qt.labs.platform` `SystemTrayIcon` works, but not as-is under
   `QGuiApplication` on Plasma.** Plasma's platform theme only offers a
   widgets-based tray, so the process aborts on start with
   `QWidget: Cannot create a QWidget without QApplication`. Two variants
   work, and neither needs a new package:
   - **A:** `QGuiApplication` with the platform theme set to `generic`. Qt then
     uses its own D-Bus tray (`QDBusTrayIcon`).
   - **B:** `QApplication` with Plasma's theme. KStatusNotifierItem goes
     through plasma-integration. Needs QtWidgets, which is part of
     `qt6-base`.
2. **`ksni` is not needed**, and it would be a poor fit: 0.3.9 depends on
   zbus 5 (we use 6) plus tokio or async-io.
3. **Destroying the window inside the app does not free enough** (ADR 0014,
   "Window lifecycle"). After the first open/close, 100–140 MB stays
   resident and keeps creeping up. A tray-only process is 24 MB PSS.

Recommendation: variant **A**, and **the window in its own process** (same
binary, started by the app; the user still sees one app). The second needs
an ADR 0014 amendment.

## What was built

- `spike/tray-icon/main.cpp`, `mainw.cpp`: minimal hosts (`QGuiApplication`,
  `QApplication`) that load a QML file.
- `spike/tray-icon/tray.qml`: a tray icon with a tooltip, a live status line
  (`Recording · N s`, updated every second), a checkable Pause item, Save and
  Quit.
- `probe.sh`, `menu.sh`, `click.sh`: check registration with
  `org.kde.StatusNotifierWatcher`, read the exported `com.canonical.dbusmenu`
  layout, and send `Activate`, `ContextMenu` and menu `Event clicked` over
  D-Bus.
- `crates/ui/qml/SpikeTray.qml` plus an environment switch in `main.rs`: the
  real app with a tray icon. A left click creates the real `Main.qml`
  window or destroys it. `measure.sh` drives N open/close cycles through
  `Activate` against the real clip folder (41 clips) and records memory.

## Measurements

### Tray icon variants (`tray.qml`, idle)

| Variant | Result | RSS | Anon | PSS |
|---|---|---|---|---|
| `QGuiApplication`, Plasma theme (today's app) | **aborts** on start | | | |
| `QGuiApplication`, `generic` theme (A) | works | 48 MB | 7.8 MB | 11.6 MB |
| `QApplication`, Plasma theme (B) | works, with warnings | 72 MB | 12.5 MB | 17.8 MB |
| `QApplication`, `generic` theme | works | 49 MB | 7.8 MB | 11.7 MB |
| `QGuiApplication`, `xdgdesktopportal` theme | aborts | | | |

Both working variants register with the watcher, export the whole menu over
dbusmenu (status line disabled, Pause as `toggle-type checkmark`, separator)
and update the status label live. Simulated clicks reach QML in both:
`Activate` → `activated(Trigger)`; menu events → `pause true`, `save`,
`pause false`; Quit ends the process.

Differences:

- **A** sends `IconName` empty, because the generic theme does not read the
  icon theme, so icons must come from a file or a resource (`icon.source`).
  We ship our own SVG anyway. `ContextMenu` gives `activated(Context)` and
  leaves the menu to the host.
- **B** resolves icon names through the Plasma icon theme. It logs
  `qt.qpa.wayland: Failed to create grabbing popup … QMenuClassWindow` at
  start and on every `ContextMenu` call: it tries to pop up a widgets
  `QMenu` on Wayland, which fails. Plasma reads the dbusmenu itself, so this
  probably doesn't matter there, but hosts that call `ContextMenu` would get
  no menu. cxx-qt-lib 0.10 has no `QApplication`, so B needs a few lines of
  our own C++ to create it, plus linking QtWidgets.

### Window created and destroyed in the app (variant A, `measure.sh`)

| State | Anon | PSS |
|---|---|---|
| idle, tray only | 14.8 MB | 24.5 MB |
| window open (#1) | 133 MB | 156 MB |
| closed after 1 cycle | 93 MB | 116 MB |
| closed after 5 cycles | **263 MB** | **286 MB** |

Each cycle leaves about 40 MB. The same with an empty clip folder is a little
less, so most of it is not the library or thumbnails. With
`MALLOC_TRIM_THRESHOLD_=0 MALLOC_ARENA_MAX=2` (as if the app called
`malloc_trim` after closing):

| State | Anon | PSS |
|---|---|---|
| closed after 1 cycle | 73 MB | 96 MB |
| closed after 3 cycles | 104 MB | 127 MB |
| closed after 8 cycles | 118 MB | 141 MB |

So most of the growth is allocator retention, but even with trimming, about
90 MB stays after the first open and it creeps by 2–3 MB per cycle. The
first window loads the GPU driver (Mesa, including its shader compiler) and
fills the QML, shader and glyph caches. None of that goes away while the
process lives. For comparison, the popup process of ADR 0013 is 59 MB PSS
today.

### No tray

With a session bus that has no `org.kde.StatusNotifierWatcher` (private
`dbus-daemon`), `SystemTrayIcon.available` is `false` in both variants.
Variant A also logs `QDBusTrayIcon encountered a D-Bus error … ServiceUnknown`.
That's enough for ADR 0014's "closing the window quits when there is no
tray".

## Surprises

- Qt's logging goes to the journal, not stderr, when stderr isn't a
  terminal. Every "silent" failure in the first runs was only that;
  `QT_FORCE_STDERR_LOGGING=1` shows it. That matters for the app under
  systemd/autostart too.
- The tray needs a `QApplication` on Plasma only because of Plasma's platform
  theme; Qt's own D-Bus tray works without widgets.
- Closing the window frees far less than expected; the GPU driver and caches
  dominate, not our view.
- `LibraryPage.qml:20` and `:26` throw `TypeError` on every window destroy:
  the bindings read `library.groups` while the page is being torn down. The
  library's follower thread (`library_bridge.rs`, one per window) only ends
  on the next D-Bus event after its object is gone, so each window also
  leaks a zbus connection until then. Both matter only if the window is
  created more than once per process.

## Not verified

- A real mouse click in the Plasma panel (left click, right-click menu). All
  clicks were sent over D-Bus. Daniel: a quick check with
  `spike/tray-icon/` (see "Reproducing") is enough.
- A tray watcher that appears **after** the app starts (login race with
  autostart). Qt's D-Bus tray watches the name, but this wasn't tested. It
  belongs in #84's real-login check.
- Other SNI hosts (waybar, GNOME with the AppIndicator extension).

## Recommendation

1. **Variant A.** At start, before creating the `QGuiApplication`, the app
   sets `QT_QPA_PLATFORMTHEME=generic` (overriding any value, since the KDE
   theme aborts). It uses `Qt.labs.platform` `SystemTrayIcon` with
   `icon.source` from our resources. No new crate, no QtWidgets, no C++. The
   window loses nothing it uses today: its look, fonts and icons are our own.
   B stays the fallback if the generic theme turns out to break something in
   the window.
2. **Amend ADR 0014: the window runs in its own process.** The resident app
   process holds the tray, the popup and the single-instance name. Opening
   the window starts `furikaerukoto-ui` again with an internal flag; closing
   it ends that process and frees everything. The user still sees one app
   named furikaerukoto: one menu entry, one tray icon, one window. Expected
   idle footprint: about 25 MB PSS for the tray plus whatever the popup
   overlay keeps between saves (re-measured in #83).
3. Fix the `LibraryPage` teardown errors in #83 regardless.

## Reproducing

```bash
cd spike/tray-icon
g++ -std=c++17 -O1 -fPIC main.cpp -o harness $(pkg-config --cflags --libs Qt6Gui Qt6Qml Qt6Quick)
QT_QPA_PLATFORMTHEME=generic QT_FORCE_STDERR_LOGGING=1 ./harness tray.qml   # variant A
QT_FORCE_STDERR_LOGGING=1 ./harness tray.qml                                # aborts on Plasma
cargo build --release -p furikaerukoto-ui
./measure.sh ../../target/release/furikaerukoto-ui generic 5                 # window cycles
```
