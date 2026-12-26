# 0029. Change the recorded screen, and show which one it is

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #132
- **Amends:** 0014 (a second way to start a recording, without the stored token)

## Context

The desktop's picker shows only on the first start. Every later start offers
the stored restore token (ADRs 0001, 0005, 0014), so the screen can only be
changed by deleting the token file. Nothing says which screen is recorded:
the "now" tab says "recording your screen", the save popup nothing.

Facts that bear on it:

- On Wayland only the portal's picker can grant a screen. We cannot offer a
  list of our own and capture from it.
- The portal can report a stream's position, size and type. We ignore the
  position today.
- It can also report a `mapping_id` (since version 5 of the interface). KDE
  puts the output's name there, such as `DP-1`. The specification only calls
  it an optional identifier, so other desktops may put something else there.
- The daemon has no connection to the compositor. The app and the window have
  one through Qt, which knows each screen's name, model and geometry.
- Screens can have different sizes, and one track of a clip has one size.
- `ClipSaved` carries only the path, and `…1` must stay compatible.

## Decision

### `ChangeSource()`
A new method without arguments or result. It returns at once, because the
picker can stay open for minutes.

- It opens a second ScreenCast session **without** the restore token, so the
  picker shows. Screens only, one at a time, as today.
- Until a screen is picked nothing else changes: `State` stays as it is, and
  a running recording goes on and can be saved.
- **Cancelled:** nothing changes. The stored token stays.
- **Picked:** the daemon stores the new token, lets running saves finish,
  ends the old capture and its session, and starts on the new screen with
  `config.toml` read again, like any start. **The buffer starts empty.**
  From `idle` or `error` this starts a recording.
- If the new capture fails to start, `State` becomes `error` as usual. The
  old recording does not come back; `Start` retries with the new screen.
- While a picker is open or a start is under way, another call does nothing.
  `Start` while a picker is open works as usual. `Stop` wins, as in
  ADR 0014: a screen picked afterwards is discarded.

A new signal `SourceChangeFailed(s reason)` reports a picker that could not
be shown. Cancelling does not send it.

### `Source`
A new read-only property, `a{sv}`, empty unless recording. Clients ignore keys
they don't know.

| Key | Type | Meaning |
|---|---|---|
| `type` | `s` | `monitor`, the only value for now |
| `position` | `(ii)` | Top left corner in the desktop's layout, if the portal reports it |
| `size` | `(ii)` | Size in the desktop's layout, if the portal reports it |
| `mapping_id` | `s` | The portal's `mapping_id` as it is, if reported; not necessarily a name |

- The order of signals is fixed: a save's `ClipSaved` or `SaveFailed` comes
  before the change of `Source` that follows it, and a new `Source` comes
  before the first `ClipSaved` of the new recording. So the last `Source` a
  client has seen is the one a clip shows.

### Naming the screen
- The app and the window match `position` and `size` against Qt's screens.
  Exactly one match gives its name and, if known, its model. Otherwise a
  screen whose name equals `mapping_id` is used. Otherwise the text is "your
  screen": we never guess.
- The name is always shown, never the model alone: two screens can be the same
  model.
- The match is made when `Source` changes and then kept, so rearranging the
  screens during a recording doesn't change the label.
- The matching is plain logic without Qt and is written test-first.

### In the interface
- **"Now" tab:** "recording DP-1", with the model if known, and a
  "change screen" button that says the buffer starts again. It is also there
  while paused and after an error.
- **Save popup:** the name joins length and size: "0:30 · 48 mb · DP-1".
- Desktop notifications stay as they are, because the daemon can't tell the
  screen's name for certain.

No new dependency.

## Consequences

- Changing the screen loses what is buffered. Whoever wants it saves first;
  that works while the picker is open.
- For as long as the picker is open there are two portal sessions.
- After a change there is a short gap without a recording: running saves
  finish first, then the new pipeline starts.
- The label is only as good as what the portal reports. Where neither the
  position nor `mapping_id` identifies one screen, it says "your screen".
- The clip file itself doesn't record its screen, so the clip library can't
  show it.
- A later story can add single windows as another `type`.

## Tested before the implementation

On 2026-12-26 with KDE (xdg-desktop-portal-kde 6.8.4, xdg-desktop-portal
1.22.2) and two unscaled 1920×1080 screens of the same model, while the
installed daemon was recording. The test program is on the branch
`spike/change-screen`.

1. **KDE fills in the position**, and it matches Qt's geometry: DP-1 at 0,0
   and DP-2 at 1920,0. `mapping_id` was `DP-1` and `DP-2`.
2. **A second session can be opened while the first one records**, from the
   same process. The first cast kept delivering frames while the picker was
   open, after it was cancelled, and with both screens cast at once. The
   daemon's own recording went on throughout.
3. **The old token still works** after a second session was cancelled, and
   after another screen was picked: no picker, about 20 ms.

Not tested: scaled or mirrored screens, other desktops, and the change itself
in the daemon (ending one recording and starting the next).

## Alternatives considered

- **Delete the token, then `Stop` and `Start`:** hardly any code, but the
  buffer is gone before the picker shows, and cancelling ends in `error`.
  Rejected.
- **An argument to `Start`:** changes the signature of an existing method, so
  it needs a new interface version. Rejected.
- **Keep the buffer across the change:** a clip would span two screens, with
  different sizes or a re-encode. Rejected.
- **Record all screens and choose when saving:** no change needed, but every
  screen costs its own encoder and memory. Rejected.
- **Use only `mapping_id`:** one string instead of matching, but the
  specification doesn't promise a name. Kept as the fallback.
- **Read the name of KWin's PipeWire stream** (`kwin-screencast-DP-1`):
  undocumented and KDE only, and `mapping_id` says the same. Rejected.
- **The screen in `ClipSaved`:** the exact answer per clip, but changes the
  signature of an existing signal. The fixed order gives the same result.
  Rejected.
- **Single windows now:** the portal offers them, but windows change size and
  close during a recording. A story of its own.
