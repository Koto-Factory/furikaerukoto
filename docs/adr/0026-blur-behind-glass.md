# 0026. Blur behind the glass surfaces

- **Status:** Accepted, amended by 0031
- **Date:** 2026-12-26
- **Issue:** #124
- **Amends:** 0008, 0013 (how the popup's surface is drawn)

## Context

The design concept blurs what lies behind its glass: 18 px behind the save
popup, 14 px behind panels, 8 px behind the length badge on thumbnails. Only
the transparency was built.

A Wayland client cannot read what is behind its own surface, so blur behind
the popup can only come from the compositor. Two ways to ask for it:

- **KWindowSystem** (`KWindowEffects::enableBlurBehind`): a new runtime
  library.
- **`ext-background-effect-v1`** (wayland-protocols, staging): not tied to
  one desktop. KWin 6.8 offers it. It needs the protocol's XML and
  `wayland-scanner` at build time and nothing new at run time.

## Decision

**Save popup**

- We use `ext-background-effect-v1` directly (`cpp/background_blur.cpp`).
  The build script generates the client code from the installed
  `wayland-protocols`.
- The blur region is the popup's rounded rectangle, in whole pixels, never
  outside the card. It follows the card's scale while it pops in and out.
- The compositor cannot fade the blur with the card. It is on while the card
  is at least half opaque, and removed before the surface goes away.
- Where the compositor has no blur, or the user turned it off (the
  protocol's `capabilities` event says so), the popup is drawn 92 % opaque
  instead of 60 %.
- The surface comes from the public `QWindow::winId()`, which is the
  `wl_surface` in current Qt. The code checks that it is one; if not, there
  is no blur. Qt's private headers would tie each build to one Qt version.
- `wayland-protocols` older than 1.45 has no such protocol. The build then
  warns and leaves blur out, so the popup is always the opaque one.

**Window**

- Panels lie only on the dot grid (32 px, 3 px dots). Blurred by 14 px, it
  is one even colour: what remains of the dots is far below one step of an
  8-bit colour. So that colour is worked out once in `Theme` and all panels
  share it, instead of running a blur per panel.
- The length badge lies on a picture and gets a real blur of the thumbnail
  behind it (`MultiEffect`, already used).

## Consequences

- Scrolling costs nothing extra for panels. If something other than the dot
  grid is ever put behind a panel, that panel needs a real blur.
- The compositor sets the popup's blur strength; it will not be exactly the
  concept's 18 px.
- Compositors without the protocol show the more opaque popup.
