# 0009. The window reads the clip folder itself

- **Status:** Accepted, amended by 0030
- **Date:** 2026-12-14
- **Issue:** #69
- **Amends:** 0001 ("every UI feature needs a D-Bus API first"; UI and CLI
  "never open clip files for writing")

## Context

The clip library (#67, #69) lists the clips, reads their metadata, makes
thumbnails, and lets the user play, copy, show, rename and trash them.
ADR 0001 makes the UI a thin D-Bus client and says every UI feature needs a
D-Bus API first. ADR 0008 left open whether the library is an exception.

Facts that bear on it:

- The clip folder is an ordinary user folder. Clips are moved, renamed and
  deleted in Dolphin, by upload tools and by hand; the library has to follow
  those changes whatever the daemon does.
- The daemon may not be running (it was stopped, crashed, or capture is off),
  and the window never starts it for reads (ADR 0006). The library should
  still show the clips then.
- The daemon's job is capture with a tight latency budget. Decoding frames
  for thumbnails, or walking a folder of hundreds of files, is work it
  should not do.
- The daemon creates clips atomically: it writes a hidden `.saving-*` file
  and links it to its final name (#15). Readers never see a half-written
  clip under a clip name.
- Both processes run as the same user with the same environment and config
  file.

## Decision

- **The window reads the clip folder directly**: listing, MP4 metadata and
  thumbnails. There is no D-Bus API for the library.
- **The window does the user's file operations itself**: rename (no
  overwrite) and move to trash (freedesktop trash spec). These are the same
  operations a file manager does on the same folder. The daemon stays the
  **only process that creates clips**; the window never writes into a clip
  file.
- **One rule for the folder.** The config path, config loading and
  `[clips] directory` / `$XDG_VIDEOS_DIR/Clips` resolution move from
  `crates/daemon` into `furikaerukoto-core`, and both processes call the same
  functions. (This also removes the UI's copy of the config-path helper.)
- **D-Bus stays the channel for the daemon's state and events.** The window
  refreshes on `ClipSaved` and also notices folder changes on its own.
- Hidden files (`.saving-*` and any other dot file) are not clips.

## Consequences

- The library works without the daemon, and the daemon gains no code.
- No new public D-Bus contract to version for listing or file operations.
- The folder rule exists once, in `core`. If the user changes
  `[clips] directory`, the window follows at its next refresh, the daemon at
  its next start; until then they can disagree. A later `ClipDirectory`
  property on the daemon could close that gap if it matters.
- ADR 0001's "every UI feature needs a D-Bus API first" now reads: every UI
  feature that needs **the daemon's state or actions** needs a D-Bus API
  first. Files at rest are not daemon state.
- Rename and trash race with other programs exactly like a file manager
  does; the window must refuse to overwrite and must cope with a file that
  vanished between listing and action.

## Alternatives considered

- **Library over D-Bus** (`ListClips`, `RenameClip`, `TrashClip`, thumbnails
  as files the daemon writes): keeps 0001 literal, but the library goes empty
  whenever the daemon is not running, the daemon does decode and I/O work in
  its capture process, and the window still has to watch the folder for
  changes made by other programs. Rejected.
- **Hybrid** (daemon reports only `ClipDirectory`, the window does the rest):
  removes the config disagreement above, but again needs the daemon running
  to show anything. Kept as a possible later addition, not needed now.
