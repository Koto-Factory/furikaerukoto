# Design concept

`concept-dark-rose-green.html` is the visual reference for the UI (ADR 0008).
Open it in a browser: it unpacks four 1280 px wide boards.

| Board | What | Story |
|---|---|---|
| now — the live buffer | buffer length, game and mic waveforms, the window the hotkey saves | built, see below |
| save notification | the "saved!" popup over a game | #68, #70 |
| clips — the library | clips grouped by day, details panel | #67, #69 |
| trim | in/out points on the waveform | #21 |

Palette: background `#0F142B` with `#1E1D2B` dots (32 px grid), panels
`#141C35` (glass: 60 % opacity, 1 px `#EDEDED` at 18 %; what lies behind is blurred, 14 px
behind panels, 18 px behind the popup, 8 px behind the length badge, ADR 0026), accents `#504C7F`
and `#776D8F`, text `#EDEDED` / `#A6A6A6`. The "rose + green" are the game
(`#E39AAB`) and mic (`#93CFA8`) waveform colours. Fonts: M PLUS Rounded 1c
(text) and Mochiy Pop One (headings).

These are the colours of the default scheme, `indigo`. `mono` (ADR 0028) has the
same layout, shapes and fonts in greys; its palette is in `crates/ui/qml/Theme.qml`.
`forest` (#139) is the same in greens, with amber `#E6C67C` for the game and leaf green
`#8CCB8F` for the mic. Errors keep `#E39AAB` in all three.

The pattern behind the pages comes with the scheme (ADR 0031): `mono` has the concept's
dots, `forest` sprigs, and `indigo` stars in `#1D2348` instead of the concept's `#1E1D2B`
dots. It can be turned off in the settings.

The "now" tab (`screenshots/now-demo.png`, ADR 0022) differs from its board where the
board would not be true: the marked box is what "save 0:30" keeps, because the hotkey
saves the whole buffer; the buttons have no hotkey badges; it says "your screen",
because the app doesn't know the game's window.

The file is a self-unpacking bundle; it loads the two fonts from Google Fonts
when opened. The app bundles its own subsets instead (`crates/ui/fonts/`).
