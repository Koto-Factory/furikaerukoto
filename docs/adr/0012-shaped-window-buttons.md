# 0012. Window buttons hover as small shapes

- **Status:** Accepted
- **Date:** 2026-12-14
- **Issue:** #75
- **Amends:** 0010 ("our own round buttons in the TabPill style")

## Context

ADR 0010 made the minimise, maximise and close buttons round, like the
tabs. Daniel wants their hover backgrounds to be small playful shapes in the
spirit of the Material Design 3 shape set (2026-12-14), which fits the
rounded, soft look of the design concept better than three identical
circles.

## Decision

- **Shapes:** each button has its own hover shape, a circle with soft waves
  around its edge: radius `r(θ) = R · (1 − d + d · cos(n · (θ − φ)))`.
  - minimise: "sunny", 8 waves, depth 0.07;
  - maximise / restore: "cookie", 6 waves, depth 0.09;
  - close: "clover", 4 waves, depth 0.2, turned 45° so the leaves sit
    between the arms of the cross.

  They are our own outlines drawn from this formula, in the spirit of M3,
  not copied from Material's assets. `R` is half of
  `Theme.windowButtonSize`; the shape is drawn as a closed polyline with
  `QtQuick.Shapes` (already a dependency).
- **Colours unchanged:** accent fill for minimise and maximise, the rose
  `danger` fill for close; the glyph turns `text` (or `background` on close)
  on hover, as now.
- **At rest** there is no shape, as now.
- **Motion:** on hover the shape fades in and grows from 85 % to full size
  in `Theme.fast`; when pressed it is darker, as now.
- **Focus:** the keyboard focus ring follows the button's shape (a
  `Theme.borderWidth` outline in `text`), so focus stays visible without
  hover.
- The click target is still the full square button, not the shape.

## Consequences

- The three buttons are told apart by shape as well as by glyph and
  colour.
- The buttons no longer share the TabPill's circle; three small shape
  definitions live in `WindowButton.qml`.
- Curved polylines are drawn with `Shape.CurveRenderer`, as the play badge
  already is; the cost is negligible for three 36 px items.
