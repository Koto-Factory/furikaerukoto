# 0019. The window edits config.toml

- **Status:** Accepted, amended by 0028 and 0034
- **Date:** 2026-12-25
- **Issue:** #96
- **Builds on:** 0009 (shared config code in `core`), 0013 (config changes by
  file event), 0014 (`Start` / `Stop`)

## Context

Settings can only be changed by editing `config.toml` by hand. #17 left
editing in the window for a later story; #96 is that story. Until now the
app only reads the file. This ADR decides who writes it, how, and when a
change takes effect.

Facts that bear on it:

- `config.toml` is the user's file. It may hold comments, its own order, and
  may be a symlink into a dotfiles repository.
- Parsing and validation live in `furikaerukoto-core` (`config.rs`,
  `locations.rs`) and are shared by the daemon and the app. Unknown keys
  and out-of-range values are errors: one bad value puts the daemon in
  `error` at its next start.
- The daemon reads the file on every start of recording, and at no other
  time. `Start` while recording is a no-op, so applying a change needs
  `Stop`, then `Start`, and `Stop` drops the buffer.
- The app follows the file for `[popup]` already (`QFileSystemWatcher`).
- The daemon may not be running when the user changes a setting.
- The `toml` crate, as we use it, only parses. Writing a `Config` back from
  scratch would lose comments and order.

## Decision

### The window writes the file
- The window process writes `config.toml` itself. There is no D-Bus API for
  settings; the daemon stays a reader. A file at rest is not daemon state
  (ADR 0009).
- `config.toml` stays the only place these settings are stored. "Start with
  the desktop" is not in it: its autostart entry is the setting (ADR 0014).

### One change, one small edit
- Each change is written at once; there is no "apply" button for the file.
  Text and number fields write when editing is finished, not per key press.
- For each change the window reads the file again, edits that one key in the
  text, validates the result with `Config::from_toml`, and only then writes
  it. So it never writes a file the daemon would reject, and never writes back
  values it read earlier.
- Comments, order and untouched keys are kept. A missing file or table is
  created with only the changed key. "Automatic" memory limit and "default"
  clip folder remove their key, because absence is how the file says that.
- The edit is a pure function in `core` (text and change in, text or
  `ConfigError` out), written test-first. Ranges shown by the controls come
  from `core` too, so they exist once.
- The write is atomic: a temporary file next to the target, with the target's
  permissions, renamed over it. A symlink is resolved first, so the link
  stays and its target is updated.

### An invalid file is never overwritten
- If the file cannot be read or is invalid, the page shows the key, line and
  reason, disables the controls that write to it, and offers to open the file.
  It recovers by itself when a file event brings a valid file.

### When a change applies
- `[popup]` applies at once, as today.
- Everything else applies when recording next starts. The page says so.
- After such a change in this window while recording, the page offers "restart
  recording" and says that it clears the buffer. It calls `Stop`, then
  `Start`. It never restarts by itself.
- While paused, nothing is offered: resuming reads the file. In `error`, the
  button only calls `Start`, which is also the retry after a config error.

### Dependency
Entry for `docs/dependencies.md`:

| Crate | Used by | Why | License | Approved |
|---|---|---|---|---|
| `toml_edit` 0.25 (`default-features = false`, `parse` + `display`) | `crates/core` (config edits, #96) | Changes one key in `config.toml` and keeps comments and order. Same repository as `toml` (toml-rs/toml). Its required crates (`indexmap`, `toml_datetime`, `toml_parser`, `toml_writer`, `winnow`) are already in `Cargo.lock`. Maintenance checked 2026-12-25: 0.25.22 released 2026-12-17, last PR merged the same day, not archived; 1.22 B downloads, 375 M in 90 days. | MIT OR Apache-2.0 | 2026-12-25 (Daniel) |

`toml` stays for reading: its spans give errors their line.

## Consequences

- Settings can be changed without the daemon running, and the daemon and its
  D-Bus interface do not change.
- Hand edits and the window can be mixed. If another program writes the file
  between the window's read and its rename, that edit is lost. The gap is
  one small read and write; we accept it rather than add locking that editors
  would ignore.
- The rename gives the file a new inode. Hard links to it break, as with many
  editors.
- The window does not know which config the running daemon loaded. If the
  file is edited elsewhere, or the window is closed after a change, there is no
  "restart recording" offer, only the standing note. A read-only D-Bus
  property could close that gap later.
- A valid value can still fail at start, for example a codec the GPU cannot
  encode. That shows up as the daemon's `error` state, not on the control.
- Two TOML crates are used directly, from one project.

## Open question for the implementation

The clip folder needs a picker. Qt Quick's `FolderDialog` may pull in a
QtWidgets dialog through Plasma's platform theme, and QtWidgets aborted
under our `QGuiApplication` in spike #81. Not tested for `FolderDialog`. #96
tests it first; if it fails, the folder is a validated text field and a picker
becomes its own proposal.

**Answered 2026-12-25 (#96):** `FolderDialog` works. Under Plasma's platform
theme with `QGuiApplication` (Qt 6.12.1, KWin virtual session), Qt shows its
own QML dialog and nothing aborts. It is in `qt6-declarative`, so there is no
new package.

## Alternatives considered

- **Settings over D-Bus (`SetConfig` on the daemon):** one writer, and the
  daemon would know what is loaded. But it needs the daemon running to change
  a setting, adds a public contract to version, and hand edits still have to
  work. Rejected.
- **Write the whole file from `Config`:** simple and needs no new crate if
  we format it ourselves, but deletes the user's comments and order.
  Rejected.
- **Edit the text ourselves with the spans `toml` gives:** no new crate, but
  missing keys, missing tables, inline tables and dotted keys all need their
  own handling. That is a TOML editor to maintain. Rejected.
- **A second file for the window's settings, layered over `config.toml`:**
  never touches the user's file, but then two files disagree and hand edits
  seem to be ignored. Rejected.
- **Restart recording automatically after a change:** always up to date, but
  throws away the buffer without asking. Rejected.
