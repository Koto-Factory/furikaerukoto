# 0018. A background start never opens the window

- **Status:** Accepted
- **Date:** 2026-12-25
- **Issue:** #84
- **Amends:** 0014 (a second launch with `--background`), 0015 ("Lifetimes": no
  tray at start)

## Context

"Start with the desktop" (ADR 0014) starts the app with `--background`: only
the tray icon, no window. Two rules break that at login:

- ADR 0015: without a tray, the app shows the window at start. The app looks
  once, when it starts. At login the tray may simply not be there yet: XDG
  autostart is not ordered after the tray's bus name
  (`org.kde.StatusNotifierWatcher`). On Daniel's Plasma 6.8 session the
  service that owns it was up only about 0.6 s before autostart began;
  other desktops order nothing.
- A second launch calls `Activate()` on the running app (ADR 0014), also
  when that launch has `--background`.

The first case has a second effect: the app remembers "no tray" for good, so
closing the window later quits it and stops recording, with the tray icon
in plain sight.

## Decision

- `--background` never opens the window at start, tray or not.
- `--background` while the app already runs does nothing and exits with
  status 0; it does not call `Activate()`.
- An app that finds no tray at start waits for
  `org.kde.StatusNotifierWatcher` to get an owner (bus signal, no polling).
  From then on it behaves as with a tray: closing the window returns to it.
- A tray seen once counts until the app quits. The watcher restarts with
  Plasma's services, and that must not turn "close the window" into "quit".
- If no tray ever appears, the app records without any surface. A normal
  launch (the menu entry) opens the window through `Activate()`; closing that
  window quits the app, as in ADR 0015.
- A start without `--background` is unchanged: it always shows the window.

## Consequences

- Logging in never puts a window on the screen, however slow the tray is.
- On a desktop without any tray, autostart records with nothing to show for it
  except the portal's own indicator. The user asked for it with the setting,
  and the menu entry still opens the window. Accepted.
- Desktop session restore is separate: a desktop that reopens the apps left
  open at logout may launch the menu entry, which shows the window.

## Alternatives considered

- **Wait a few seconds for the tray, then open the window:** any limit is a
  guess, and a slow login would still get the window. Rejected.
- **Order the autostart entry after the tray:** the autostart spec has no
  such ordering; `X-KDE-autostart-phase` is Plasma-only. Rejected.
