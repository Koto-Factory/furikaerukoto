# Design concept

`concept-dark-rose-green.html` is the visual reference for the UI (ADR 0008).
Open it in a browser: it unpacks four 1280 px wide boards.

| Board | What | Story |
|---|---|---|
| now — the live buffer | buffer length, game and mic waveforms, the window the hotkey saves | later |
| save notification | the "saved!" popup over a game | #68, #70 |
| clips — the library | clips grouped by day, details panel | #67, #69 |
| trim | in/out points on the waveform | #21 |

Palette: background `#0F142B` with `#1E1D2B` dots (32 px grid), panels
`#141C35` (glass: 60 % opacity, 1 px `#EDEDED` at 18 %), accents `#504C7F`
and `#776D8F`, text `#EDEDED` / `#A6A6A6`. The "rose + green" are the game
(`#E39AAB`) and mic (`#93CFA8`) waveform colours. Fonts: M PLUS Rounded 1c
(text) and Mochiy Pop One (headings).

The file is a self-unpacking bundle; it loads the two fonts from Google Fonts
when opened. The app bundles its own subsets instead (`crates/ui/fonts/`).
