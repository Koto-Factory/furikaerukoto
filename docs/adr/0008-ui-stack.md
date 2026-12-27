# 0008. UI stack: plain Qt Quick, bundled fonts, design concept

- **Status:** Accepted, amended by 0026, 0027, 0028, 0031 and 0033
- **Date:** 2026-12-14
- **Issue:** #65
- **Amends:** the brief's UI row ("Qt 6 + Kirigami through cxx-qt")

## Context

v0.1 shipped a minimal Kirigami window (#17) that was only meant for
testing. The interface now follows a fully custom design concept ("dark
rose + green", `docs/design/`): its own colours, rounded pill buttons,
glass panels, a dotted background and two Japanese display fonts. Kirigami's
value is its adaptive KDE look and its page stack. A fully custom look
overrides most of the first, and the app has three fixed tabs, so it needs
little of the second. Its components would have to be restyled or avoided
one by one.

Daniel decided the product questions on 2026-12-14; this ADR records them.

## Decision

- **Stack:** the window is plain Qt Quick (`QtQuick`, `QtQuick.Layouts`,
  `QtQuick.Controls.Basic` where a control is needed) with our own
  components. Kirigami is no longer used. cxx-qt stays, and so does the
  tested Rust D-Bus client in `crates/ui` (`dbus`, `watch`, `follow`,
  `model`).
- **Look:** the design concept in `docs/design/` is the visual reference.
  Every colour, font, size, radius and spacing lives in the `Theme`
  singleton; components read only from it (the brief's theme-layer rule).
- **Fonts:** M PLUS Rounded 1c (400, 500, 700, 800) for text and Mochiy Pop
  One for headings, both SIL OFL 1.1, are subset to Latin, kana and the
  symbols the UI uses, and compiled into the binary as Qt resources.
- **Clip names** live in the file name: renaming a clip renames the file.
  A clip that still has its `Clip_YYYY-MM-DD_HH-MM-SS` name (#15) is shown
  as "no name yet".
- **Playback** opens the clip in the desktop's default player until the
  trim editor (#21) brings a built-in player.
- **Save popup** is an overlay on the desktop, not a window: a
  layer-shell surface (`layer-shell-qt`, QML module `org.kde.layershell`)
  on the overlay layer, anchored to the top right of the active monitor,
  exactly the size of the card, with no keyboard focus. It is mapped only
  while it shows. On compositors without layer-shell (GNOME) there is no
  popup; the desktop notification (#19) still reports the save.

How the UI gets clip files and metadata, and which process shows the save
popup on real saves, are not decided here (#69, #70). ADR 0001 says every UI
feature needs a D-Bus API first; #69 decides whether reading the clip
folder directly is an exception.

## Consequences

- The look is the same on every desktop and does not follow the KDE colour
  scheme. Light mode and accessibility (contrast, focus, keyboard) are our
  own work.
- One runtime dependency swapped: `kirigami` out, `layer-shell-qt` in
  (already required by Plasma itself); the binary grows by the font
  subsets (a few hundred KB).
- The popup works on KDE, Hyprland and Sway, not on GNOME.
- Every component (buttons, tabs, scroll bars) is ours to build and keep.
- Renamed clips keep their name anywhere the file goes (file manager,
  uploads), but the save time must come from the file, not from its name.
