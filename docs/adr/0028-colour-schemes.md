# 0028. Colour schemes, including the app icon

- **Status:** Accepted, amended by 0031
- **Date:** 2026-12-26
- **Issue:** #129
- **Amends:** 0008 (the concept as the only look), 0019 (what applies at once)

## Context

The app has one look, the blue-purple of the design concept (ADR 0008). Not
everyone likes it. Daniel wants a choice of schemes, first a monochrome one,
and in monochrome the app icon is to be monochrome too.

Facts that bear on it:

- Almost every colour is in the `Theme` singleton. Exceptions: `Logo.qml` has
  its own, and `Theme` repeats some RGB values for its transparent colours.
- The window and the save popup run in two processes (ADR 0015). Both already
  follow `config.toml` by file event.
- The daemon rejects a config with an unknown key or value.
- The icon is shown from three kinds of source:
  1. what we draw or hand over ourselves: the header logo and the tray icon
     (`icons/tray.png`, a Qt resource);
  2. the running window's icon, which a client can set through
     `xdg-toplevel-icon-v1`. KWin 6.8.4 offers it and Qt 6.12.1 contains
     support for it;
  3. the name `fyi.yoroi.Furikaerukoto`, looked up in the icon theme by the
     desktop: application menu, notifications, and possibly the task bar. The
     file is in `/usr/share/icons` and belongs to the package, so the app
     cannot change it.
- Icon lookup prefers `$XDG_DATA_HOME/icons` (`~/.local/share/icons`) over
  `/usr/share/icons`.

## Decision

### Setting
- `[appearance] color_scheme` in `config.toml`: `"indigo"` (today's look, the
  default) or `"monochrome"`. The type lives in `core`, test-first.
- An unknown scheme is an error, like every other value (ADR 0019).
- It applies at once in both processes, like `[popup]`, and never leads to
  "restart recording". While the file is invalid, the last scheme stays.
- Both processes read it before their first frame.

### Colours
- `Theme` stays the only place components read from (ADR 0008). Inside it,
  each scheme is one palette with the same roles; transparent colours are
  derived from the palette.
- The concept in `docs/design/` stays the reference for layout, shapes and
  fonts in every scheme, and for the colours of `indigo`.
- "In use" becomes a role of its own. Today it borrows the microphone's
  green, which in monochrome would be a dim grey.
- Draft of `monochrome`, final after Daniel has seen screenshots:

  | Role | indigo | monochrome |
  |---|---|---|
  | background / dots | `#0F142B` / `#1E1D2B` | `#121212` / `#202020` |
  | panel / ink | `#141C35` / `#1E1D2B` | `#1C1C1C` / `#202020` |
  | accent / soft accent | `#504C7F` / `#776D8F` | `#4F4F4F` / `#858585` |
  | text / muted text | `#EDEDED` / `#A6A6A6` | the same |
  | game wave / dimmed | `#E39AAB` / `#5A3541` | `#EDEDED` / `#5C5C5C` |
  | mic wave / dimmed | `#93CFA8` / `#30473A` | `#8C8C8C` / `#383838` |
  | in use | `#93CFA8` | `#EDEDED` |
  | errors | `#E39AAB` | `#E39AAB` |

  Text on a panel has a contrast of 14.6:1, muted text 7.0:1, text on the
  accent 7.0:1. Errors keep their colour so that they stand out.

### App icon
- There is a second drawing of the icon, the same shapes in greys. The header
  logo, the tray icon and the window icon switch to it with the scheme.
- For everything that looks the icon up by name, the app process writes the
  grey icon to
  `$XDG_DATA_HOME/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg`
  when the scheme is `monochrome`, and removes it when it is `indigo`. It
  checks this at start and on every change of the scheme.
- It only ever creates a missing file, and only removes or replaces one whose
  content is an icon we shipped. A user's own icon there is left alone.
- Only the app process does this. The window process, demos and screenshots
  never write it.
- The `.desktop` file, the app ID and the icon's name do not change, so the
  portal's view of the app (ADR 0005) stays the same.

No new dependency.

## Consequences

- More schemes, such as the crimson one in #27, are one more palette and, if
  wanted, one more icon.
- A mistyped scheme by hand stops the next recording from starting, with key
  and line in the error. We accept that for one rule for the whole file.
- The app writes a file outside its own folders. Uninstalling the package
  while `monochrome` is set leaves it behind; the guide says how to remove it.
- The icon in the application menu belongs to the user, not the machine:
  other users keep the normal one.
- Until the app has run once with the scheme, the menu shows the normal icon.
- Every new colour needs a value per scheme, and changes to the look have to
  be checked in each.
- A light scheme needs more than a palette: components assume light text on
  dark fills. It is not part of this.

## Open question for the implementation

Not tested yet: whether Plasma shows a changed icon file at once or only after
the next login, and whether its task bar uses the window's icon or the one by
name. #129 tests this first. It writes the file above into Daniel's home, so
it needs his OK. If an icon stays old until the next login, that goes into the
guide. If the override does not work at all, this ADR is revised first.

## Alternatives considered

- **Leave the app icon as it is:** simplest, and nothing to write outside our
  folders. Daniel wants the icon to follow the scheme. Rejected.
- **A user copy of the `.desktop` file with another `Icon=`:** hides later
  changes to the packaged entry, and the portal reads that entry to identify
  the app (ADR 0005). Rejected.
- **A monochrome icon for everyone:** no switching, but changes the default
  look. Rejected.
- **A lenient `color_scheme` that falls back to the default:** a typo could
  not stop a recording, but it would be the only key that hides its mistakes.
  Rejected.
- **Free colours in the config:** any taste, but unreadable combinations and
  far more to test. Rejected for now.
- **Follow the KDE colour scheme:** fits the desktop, but ADR 0008 chose one
  look on every desktop. Rejected.
