# 0015. The window runs in its own process; the tray uses Qt's D-Bus tray

- **Status:** Accepted, amended by 0018 and 0034
- **Date:** 2026-12-14
- **Issue:** #81
- **Amends:** 0014 ("Window lifecycle", "Tray icon technology")

## Context

ADR 0014 puts the tray icon, the save popup and the window into one resident
process, `furikaerukoto-ui`. It creates the window on demand and destroys
it on close. ADR 0014 left the tray technology to a spike and said to
revisit the window if an idle app stays "much larger" than the popup process.

Spike #81 (`docs/spikes/0002-tray-icon.md`, 2026-12-14, Plasma 6.8.4,
Qt 6.12.1, Mesa 26.3.2) found:

- `Qt.labs.platform` `SystemTrayIcon` **aborts** under `QGuiApplication`
  with Plasma's platform theme (`QWidget: Cannot create a QWidget without
  QApplication`). It works with the `generic` platform theme, through Qt's
  own `QDBusTrayIcon`: 11.6 MB PSS idle, full dbusmenu, live labels,
  checkable items, and clicks reach QML. `QApplication` with the Plasma theme
  also works, at 17.8 MB PSS. It needs QtWidgets and our own C++ (cxx-qt-lib
  has no `QApplication`), and logs failed Wayland popups for widget menus.
- With the real window created and destroyed in the app:

  | | PSS after closing |
  |---|---|
  | before the first open (tray only) | 24.5 MB |
  | 1 cycle | 116 MB (96 MB with `malloc_trim`) |
  | 5 cycles | 286 MB |
  | 8 cycles, with `malloc_trim` | 141 MB |

  The first window loads the GPU driver and fills the QML, shader and glyph
  caches. None of that is freed while the process lives. Trimming the heap
  stops most of the growth but not the ~90 MB floor.
- `SystemTrayIcon.available` is `false` when there is no
  `org.kde.StatusNotifierWatcher`.

## Decision

### Two processes, one app
- The **app process** is the resident `furikaerukoto-ui` from ADR 0014. It
  holds the tray icon, the save popup and the bus name
  `fyi.yoroi.Furikaerukoto.App`, and starts and stops recording. It never
  creates the window.
- The **window process** is `furikaerukoto-ui --window`, the same binary.
  The app starts it as a child process when the window is to be shown.
  Closing the window ends that process, so all of its memory goes back to
  the system.
- The user still sees one app named furikaerukoto: one menu entry, one
  tray icon, one window. `--window` is internal: the `.desktop` file and
  autostart start the app process, not the window.

### Showing the window
- `fyi.yoroi.Furikaerukoto.App1` gets two methods: `Activate()` (ADR 0014)
  and `Quit()`.
- `Activate()` (from a second launch or a tray left-click) starts the window
  process if none runs. If one runs, the app asks it to raise its window: the
  window process owns `fyi.yoroi.Furikaerukoto.Window` with
  `fyi.yoroi.Furikaerukoto.Window1.Raise()`. A left click while the window is
  shown closes it, as in ADR 0014.
- Raising or focusing on Wayland may need an xdg-activation token, which a
  tray click doesn't always pass along. #83 checks what KWin does with a
  newly started window process and with `Raise()`. If focus is refused,
  the window still appears; we don't work around focus-stealing prevention.

### Lifetimes
- The app watches its child. When the window process exits (closed or
  crashed), the app only forgets it; there is no restart.
- Quit in the tray menu ends the window process (`SIGTERM`), then the app.
  Quit in the window calls `App1.Quit()`, so both paths end the same way.
  The child also sets `PR_SET_PDEATHSIG`, so a crashed app takes its window
  along and never leaves a window with no tray behind.
- `--window` started without a running app (development, scripts) works as
  a standalone window and quits on close.
- Without a tray (`available` is `false`), the app shows the window at
  start and quits when the window process exits, as ADR 0014 requires.

### Tray: Qt's D-Bus tray
- The app process sets `QT_QPA_PLATFORMTHEME=generic` before it creates
  its `QGuiApplication`, overriding any value, and uses `Qt.labs.platform`
  `SystemTrayIcon` with `icon.source` from our Qt resources (the generic
  theme doesn't read the icon theme).
- The window process removes that override from its own environment, so
  it starts with the user's theme as today. The window doesn't need the
  tray.
- No new crate, no QtWidgets. `QApplication` with the Plasma theme stays
  the fallback if the generic theme breaks something in the app process.

### Memory budget
- The app process is resident for the session. #83 measures it idle and
  after the first save popup. The popup's layer-shell overlay also loads
  the GPU driver on first show. If that pushes the app well above today's
  popup process (59 MB PSS), the popup gets its own short-lived process by
  the same pattern, through a new ADR.

## Consequences

- Closing the window gives all of its memory back; the window's cost exists
  only while it's open.
- Opening the window costs a process start, about 0.3 s until the window
  shows (ADR 0013 measured 0.26 s to full size).
- Two small private interfaces instead of one (`App1` with `Activate` and
  `Quit`, `Window1` with `Raise`); both are documented in `docs/dbus.md`
  but are not public API.
- The window's state (tab, selection, scroll position) is lost on close.
  Settings live in `config.toml`, so nothing user-made is lost.
- The `LibraryPage` teardown errors and the library's lingering follower
  thread found in the spike no longer accumulate, because each window lives
  once. They're still fixed in #83.
- The app process runs with the generic platform theme, which only affects
  the tray menu's rendering by the host (dbusmenu) and the popup.

## Alternatives considered

- **Window in the app process, destroyed on close (ADR 0014 as written):**
  keeps 100–140 MB after the first open and grows per cycle. Rejected by
  the measurements.
- **Same, with `malloc_trim` after close:** still ~90 MB above idle and
  slowly growing. Rejected.
- **Hide the window instead of destroying it:** keeps the whole window
  resident. Rejected.
- **`QApplication` with the Plasma theme:** works, but needs QtWidgets, our own
  C++ to create the application, and logs failed widget popups on Wayland.
  Kept as the fallback.
- **`ksni` crate:** pulls zbus 5 next to our zbus 6, plus an async runtime,
  and moves the menu into Rust. Rejected.
