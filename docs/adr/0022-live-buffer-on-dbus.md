# 0022. The live buffer on D-Bus: `SaveLast` and `LiveBuffer`

- **Status:** Accepted, amended by 0020
- **Date:** 2026-12-25
- **Issue:** none yet (the "now" tab)

## Context

The design's "now" tab (`docs/design/`) shows the replay buffer while it
runs: how much is held, waveforms of the game sound and the microphone, the
setup in use, and two buttons, "save 0:30" and "save all". The interface
`fyi.yoroi.Furikaerukoto1` gives it only the state, the buffered seconds and
the buffered bytes. Missing are:

- a save of less than the whole buffer;
- the loudness of the buffered audio. The buffer holds AAC packets, so
  computing it on request would mean decoding up to 30 minutes of audio;
- the buffer length, codec, size, frame rate and clip folder **in use**. The
  window can read `config.toml`, but the daemon reads it only at a start, so
  the file may already say something else.

ADR 0009 asks for a D-Bus API for everything that is the daemon's state.
Capture runs on a tight budget, and the window is closed most of the time.

## Decision

Two compatible methods, no new property and no new signal.

### `SaveLast(u seconds) → s path`
- Saves the last `seconds`, from the last keyframe at or before
  `now − seconds` (ADR 0002's rule with a shorter N), so the clip is up to
  one GOP longer. More than the buffer holds saves the whole buffer.
- Signals, errors, notifications and the popup are those of `Save`. 0 fails
  with `SaveFailed`.
- The global shortcut still saves the whole buffer. There is no second
  shortcut.

### `LiveBuffer() → a{sv}`
- One reply with the setup in use and the levels of each audio track
  (keys in `docs/dbus.md`); empty unless recording. A dictionary, so entries
  can be added without breaking clients.
- Clients ask when they need it. Levels are **never signalled**. The window
  asks twice a second, only while the "now" tab is on screen and the state is
  `recording`.
- Tracks are keyed by role (`system`, `microphone`). A track that is off or
  delivers nothing is missing.

### Metering
- A pad probe on the raw audio in front of each AAC encoder takes the peak
  of every buffer. It never changes or delays the audio.
- Each track keeps one byte per 100 ms of running time (ADR 0004), for the
  configured window plus 1 s: 610 bytes for 60 s, 18 kB for the longest
  buffer. The history lives and ends with the capture.
- A level is the peak in decibels, from 0 (−60 dBFS or less) to 255 (full
  scale). Linear peaks would show normal speech as almost nothing.
- The reply starts at the first buffered video packet, so it never shows
  more than a save would write.

## Consequences

- Metering runs all the time while recording, whether or not anyone looks:
  otherwise the page would open with an empty history. Measured cost: about
  0.7 µs per audio buffer, some 47 buffers a second and track, so well below
  0.01 % of one core.
- While the tab is visible, a reply carries about 1.2 kB for a 60 s buffer
  and up to 36 kB for 30 minutes, twice a second.
- The window can now show what is really in use, which also covers the
  config disagreement ADR 0009 left open, for this page.
- The "game" waveform is all system audio, as in the clips (ADR 0007).

## Alternatives considered

- **Levels as a property or signal:** `PropertiesChanged` would send them all
  the time to every client that follows the daemon, including the tray.
  Rejected.
- **Separate properties for length, codec, size, folder:** idiomatic, but
  five more members, and they could disagree with the levels of the same
  moment. Rejected.
- **A `level` element in the pipeline:** posts a bus message per interval
  and needs a pipeline change; the probe is less work. Rejected.
- **Metering only while the tab is open:** saves next to nothing and shows an
  empty past. Rejected.
