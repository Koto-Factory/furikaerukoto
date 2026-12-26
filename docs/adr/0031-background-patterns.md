# 0031. A background pattern per colour scheme, and `mono`

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #157
- **Amends:** 0008 (the dotted background), 0026 (what may lie behind a
  panel), 0028 (what a scheme may change, the name `monochrome`)

## Context

Every scheme shows the concept's dots behind the pages. Daniel wants a scheme
to bring its own design instead: leaves for `forest` (#139), something new for
`indigo`, and the dots for the grey scheme only. The patterns can be turned
off, and the grey scheme is to be called `mono`.

Two decisions stand in the way:

- ADR 0028 lets schemes differ in colours and icon only.
- ADR 0026 does not blur behind the window's panels. It works out one even
  colour from the dots and says that anything else there needs a real blur.

The reason for the second is evenness, not the dots themselves. So we measured
the dots and six drafts: each repeated without a seam, blurred with a sigma of
14 px, then covered by the 60 % panel. "Spread" is the largest difference
between two places, in steps of an 8-bit colour channel.

| Pattern | Repeats every | Area covered | Spread, blurred | Spread, under the panel |
|---|---|---|---|---|
| dots (today) | 32 px | 2.7 % | 0.08 | 0.03 |
| A: scattered leaves | 64 px | 6.6 % | 0.26 | 0.11 |
| B: sprigs | 64 px | 8.0 % | 1.31 | 0.52 |
| C: ginkgo | 64 px | 7.3 % | 1.23 | 0.49 |
| D: blossoms | 64 px | 12.4 % | 1.03 | 0.41 |
| E: stars | 64 px | 4.5 % | 0.61 | 0.24 |
| F: waves | 32 px | 29.3 % | 0.00 | 0.00 |

All stay below one step under the panel, so one colour is still right.

These are drafts rendered outside the app: A to C in the `forest` colours, D to F in
`indigo`'s, the dots in both.

Measured again as the app draws them, in their final colours, the spread under
the panel is 0.02 for the dots, 0.52 for the sprigs and 0.49 for the stars.

`monochrome` was released in 0.3.0. An unknown scheme makes the whole file
invalid and stops the next recording from starting (ADR 0028), so a plain
rename would break existing files.

## Decision

### Patterns
- A scheme has a pattern as well as a palette: `mono` the dots, `forest` the
  sprigs (B), `indigo` the stars (E).
- `indigo`'s stars are `#1D2348`, bluer than its dots were. The concept's
  `#1E1D2B` is almost grey and looks wrong on the blue background. The other
  places that use that colour keep it.
- The pattern comes with the scheme and changes at once with it. It cannot be
  chosen separately, only turned off.
- A pattern is small motifs in one colour, the palette's `backgroundDot`
  (renamed `backgroundPattern`), on a tile of at most 64 px.
- Its spread under the panel must stay below one step, measured as above when
  a pattern is added or changed. Then panels keep one shared colour, worked
  out from the area the scheme's pattern covers instead of always from the
  dots. A pattern that misses this is not used without a new ADR.
- The patterns are drawn in QML by the component that draws the dots today,
  renamed from `DotBackground` to `PatternBackground`. SVG files would need
  `qt6-svg`.
- The save popup has no pattern and does not change.
- The final shapes follow after screenshots from the app.

### Turning them off
- A switch in the settings under "appearance" turns the patterns off, for
  every scheme. The page is then the plain background colour, and the panel
  colour is worked out without a pattern.
- The key is `[appearance] background_pattern`, `true` or `false`,
  `true` by default. It applies at once, like `color_scheme`.

### `mono`
- The grey scheme is called `mono` in the settings, in `config.toml`, for
  `--scheme` and in the docs.
- `"monochrome"` is still read and means `mono`. Error messages
  and docs name only `mono`. The app does not rewrite the file by itself;
  choosing a scheme in the settings writes the new name.

No new dependency.

## Consequences

- A new scheme can reuse the dots or add one drawing and its covered area.
- Scrolling still costs nothing extra for panels.
- The covered area is a number written down next to the drawing. Whoever
  changes the drawing has to measure it again.
- Layout, shapes of components and fonts stay the same in every scheme.
- Large shapes and pictures stay impossible.
- The default look changes: `indigo` no longer has the concept's dots or
  their colour.
- An older version does not know `mono` or `background_pattern` and rejects a
  file that has them. Going back a version means editing the file.

## Alternatives considered

- **Pictures or large shapes, such as a treeline:** more character, but every
  panel needs a real blur, also while scrolling, and text on the background is
  harder to read. Rejected for now.
- **A choice of pattern, separate from the scheme:** any mix of colours and pattern, but
  one more key, and every combination would have to be checked. Rejected.
- **One pattern for every scheme:** least work, but no scheme has a character
  of its own. Rejected.
- **Rename without reading the old name:** one spelling only, but it stops
  recording for everyone who uses the grey scheme today. Rejected.
