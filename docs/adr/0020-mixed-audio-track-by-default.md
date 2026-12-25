# 0020. One mixed audio track by default

- **Status:** Accepted
- **Date:** 2026-12-25
- **Issue:** #98
- **Amends:** 0003 (tracks), 0007 (track order and titles), 0022 (where audio is
  metered)

## Context

ADR 0003 gives system audio and the microphone a track each, so users can
mute one of them later. It also notes the cost: many players and editors use
only the first audio track. Someone who opens a shared clip usually hears the
game and the voice chat, but not the person who made the clip.

Most clips are shared as they are. For those, one track with everything in it
is the expected result. Separate tracks help only people who edit.

Facts that bear on it:

- Saving copies encoded packets and never re-encodes (ADR 0002, ADR 0003).
  Encoded AAC tracks can't be added together, so a mix has to be made before
  the encoder, while recording.
- Both sources can go quiet or stall independently: a device is unplugged, or
  the default device changes (#13).
- Two audio tracks cost about 5–7 % of one CPU core (spike #6).

## Decision

### The setting
- New key `tracks` under `[audio]` in `config.toml`:
  - `"mixed"` (default): one audio track with all enabled sources.
  - `"separate"`: one track per source, exactly as in ADRs 0003 and 0007.
- `system` and `microphone` still decide **which** sources are recorded;
  `tracks` only decides how they are stored.
- A file without the key gets `"mixed"`. This changes the clips of existing
  users on purpose. Clips already saved are not touched.
- Like the other audio settings, it applies when recording next starts.

### The mix
- With both sources on, GStreamer's `audiomixer` adds them at equal, unchanged
  volume before a single AAC encoder. Codec and bitrate stay as in ADR 0003.
- Each source is converted to 48 kHz stereo and has its gaps filled **before**
  the mixer, so a device switch on one side doesn't shift the other.
- A source that delivers nothing counts as silence. It must neither mute nor
  hold up the other.
- With only one source on, there is no mixer: the pipeline is today's.
- The "now" tab keeps a waveform per source: with a mixer, ADR 0022's levels are
  taken from each source in front of the mixer, not in front of the encoder.

### Titles
- A track from the mixer is titled **"Mixed"**. A track with a single source
  keeps "System" or "Microphone". The title stays the contract (ADR 0007).
- "Mixed" means both sources were switched on. It does not promise that both
  were audible.
- The clip library shows "Mixed" as "game + mic".

### Dependencies
- None new for the mix: `audiomixer` is part of `gst-plugins-base`.

## To verify in the story (#99)

- **Stalled sources:** that `audiomixer` keeps running when one live source
  stops or never delivers, and how much latency it needs. If it can't, this
  ADR is wrong as written and gets revised before merge.
- **Sync:** that the mixer's timestamps keep the audio in sync with the video
  under ADR 0004's timing.
- **Clipping:** two loud sources can add up to more than full scale and
  distort. Measure it with full-scale test tones and a real game. If it is
  audible, add a limiter after the mixer. Which one, and whether it needs a
  new system package, is proposed then.
- **CPU:** one encoder instead of two should cost less; the mixer adds some
  back. Not measured yet.

## Consequences

- A clip plays with everything in it in any player, browser or chat app.
- **A mixed clip can't be split later.** A microphone that was too loud, or a
  sentence that shouldn't be in there, stays in. Users who edit must choose
  `"separate"` before recording.
- With `microphone = true` as the default, the user's voice is now heard by
  everyone they send a clip to. Before, it was often hidden in a second track.
  The README has to say so, and how to switch the microphone off.
- `"separate"` keeps its known problem when shared unedited.
- There are two audio layouts to test instead of one.
- A source that is missing or fails costs only itself (ADR 0021), in the mix as
  well: the other one goes on. Which sources failed is still only in the log.

## Alternatives considered

- **Keep separate tracks as the default:** the best result for editing, but
  the wrong one for sharing, which is what most clips are for. Rejected.
- **Mixed track first, then both separate tracks:** plays correctly and stays
  editable. But it runs three encoders all the time, and editors that import
  every track play all audio twice. Rejected.
- **Mix when saving:** would allow choosing per clip, but means decoding and
  re-encoding the audio on every save, against ADR 0003's save path. As an
  export step it could fit the editor (#21) later. Rejected for saving.
- **Microphone off by default:** one track without any mixing, but the
  user's own voice would be missing from their clips. Rejected as the
  default; `microphone = false` does this today.
