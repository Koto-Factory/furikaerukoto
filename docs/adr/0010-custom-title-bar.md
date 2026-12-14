# 0010. Custom title bar: the header is the title bar

- **Status:** Accepted, amended by 0011 and 0012
- **Date:** 2026-12-14
- **Issue:** #75
- **Amends:** 0008 (look)

## Context

ADR 0008 gives the window a fully custom look, but leaves the window frame
to the desktop. KWin draws its title bar in the KDE colour scheme; GNOME has
no server-side decorations, so Qt draws its own plain fallback bar; tiling
compositors draw none. Above our dark header, either bar looks foreign, and
the window looks different on every desktop.

The header (`AppHeader.qml`) is already an 80 px bar with the brand and the
tabs, and has empty space between them.

## Decision

- **No native frame:** the main window sets `Qt.FramelessWindowHint`. On
  Wayland, Qt then asks the compositor (xdg-decoration) for client-side
  decorations, and draws none of its own.
- **The header is the title bar.** No second bar is added.
  - Dragging an empty part of the header moves the window with
    `Window.startSystemMove()`, so the compositor still does snapping,
    tiling and moving across screens.
  - Double-clicking an empty part maximises the window, or restores it.
  - Minimise, maximise/restore and close buttons sit at the right of the
    header, after the tabs: our own round buttons in the TabPill style,
    with sizes and colours from `Theme`, keyboard focus and accessible
    names.
- **Resizing:** invisible strips along every edge and corner call
  `Window.startSystemResize(edges)`. They are off while the window is
  maximised or full screen.
- **No shadow or rounded corners of our own.** The window stays a
  rectangle with an opaque background, so no translucent surface and no
  input-region work.
- The save popup (ADR 0008) is unchanged: it was frameless already.

## Consequences

- The window looks the same on KDE, GNOME and tiling compositors.
- We give up what the native frame gave for free: KWin's border and shadow,
  the right-click window menu on the title bar, and title-bar buttons
  configured in KDE settings (order, extra buttons such as "keep above").
  Compositor shortcuts (Alt+F3, Meta+drag, tiling keys) still work.
- Window buttons, the drag area and the resize strips are ours to build,
  test and keep accessible.
- Some compositors (for example tiling ones with their own borders) may
  still draw a frame; that is the user's setting, not ours to fight.
- If KDE users ask for the native frame back, a setting can turn the
  hint off; that would be a new decision.
