# 0011. Rounded window corners

- **Status:** Accepted
- **Date:** 2026-12-14
- **Issue:** #75
- **Amends:** 0010 ("no shadow or rounded corners of our own")

## Context

ADR 0010 hid the native frame and kept the window a plain opaque
rectangle, to avoid a translucent surface. With the frame gone, the square
corners look harsher than the rest of the design, which is rounded
throughout (cards 20 px, panels 24 px, pill buttons). Daniel asked for a
15 px window radius on 2026-12-14.

Qt Quick's `clip` only clips to rectangles, and the library grid scrolls
under the bottom corners, so rounding only the background would leave clip
cards poking out of the corners.

## Decision

- **Radius:** 15 px (`Theme.radiusWindow`) while the window is in its normal
  state; square (0 px) while maximised or full screen, where the corners
  meet the screen edge.
- **Translucent surface:** the window's `color` is transparent, so the
  corners outside the radius show the desktop. Qt asks for an alpha buffer
  when the window colour has alpha.
- **Masking:** everything inside the window (dotted background, header,
  pages, resize strips) sits in one item that is rendered as a layer and
  masked to a rounded rectangle with `MultiEffect` (`QtQuick.Effects`,
  already a dependency). The layer is on only while the radius is not 0.
- **Edge:** a 1 px `Theme.glassBorder` outline follows the rounded edge, so
  the window stays distinct from a dark wallpaper; there is still no
  shadow.
- Everything else in ADR 0010 stands.

## Consequences

- The window matches the rounded design.
- While not maximised, the whole window is drawn into one offscreen texture
  and then masked: one more full-window pass and about 4 MB more GPU memory
  at 1280×880 (more on HiDPI). The window is mostly static, so this is
  small, but it is not free.
- The transparent corners still take input (no input region is set): a
  click in the 15 px corner hits the window, not what is behind it.
- Some compositors or drivers may show a translucent window badly (for
  example, black corners without alpha support). On those it falls back to
  dark square-ish corners, not to a broken window.
- `--screenshot` renders the window square: under the offscreen platform an
  item grab through a layer with an effect comes out empty (the save
  popup's `--demo-popup --screenshot` is empty for the same reason).
