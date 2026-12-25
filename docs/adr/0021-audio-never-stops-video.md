# 0021. Audio never stops video; Bluetooth microphones are opt-in

- **Status:** Accepted
- **Date:** 2026-12-25
- **Issue:** #62
- **Amends:** 0006 (capture failing later), 0007 (tracks left out)

## Context

All sources run in one pipeline (ADR 0002), and any error in it ends the
capture (ADR 0006). So audio problems cost the video:

- Without a microphone or an output, WirePlumber answers `pipewiresrc` with
  "no target node available" and the whole start fails.
- If nothing answers (no session manager), `pipewiresrc` blocks its state
  change for 30 s, and the pipeline's with it (measured, PipeWire 1.6.12).
- A source that fails later ends the capture and drops the buffer.

Also, recording a Bluetooth headset's microphone switches the headset to its
low-quality headset profile. A replay buffer records all the time, so the
headset would sound bad for as long as furikaerukoto runs.

Making audio errors non-fatal was tried in #59 and reverted: it hid the
cause of a failed start and contradicted ADR 0006 without an ADR.

## Decision

### An audio failure ends only its track
- Each audio track, source to `appsink`, is a bin with a **locked state** in
  the one pipeline. It starts on its own thread once video plays, with the
  pipeline's clock and base time, so timestamps stay comparable (ADR 0004).
- An error from inside such a bin, a failed start of it or its end of stream
  ends that track: the reason is logged, the bin is stopped (which releases
  the device), and video and the other track go on. Clips have the track up
  to the failure; once that part has left the buffer they have no such
  track, as ADR 0007 already says for empty ones.
- Every other error ends the capture as before (ADR 0006), and
  `CaptureError::Start` shows its cause. Audio errors never appear there.
- A failed track stays off until the next start. `Capture::lost_audio()`
  lists the failures; a restart clears them.
- Stopping never waits for an audio source that hangs while starting.

### Only devices that exist are recorded
- Each start lists the audio devices with GStreamer's PipeWire device
  provider (`gst-plugin-pipewire`, already required), for at most 2 s.
- No output leaves out "System", no input leaves out "Microphone", each with
  a log line. If the list fails or is empty, both configured sources are
  tried: a failure costs nothing but the track.
- Which tracks to record is a pure function in `core` (`audio_plan`).

### Bluetooth microphones are opt-in
- If the default input is a Bluetooth device, the microphone is not
  recorded, and the log says why. `[audio] bluetooth_microphone = true`
  records it.
- If the provider names no default input, one Bluetooth input is enough to
  leave the microphone out.

### Long gaps stay as they are
`audiorate` fills a stall with silence in one burst when the source returns.
Measured on the dev system (software video, one of two tracks stalled):

| Gap | Burst (one thread) | Longest wait for the buffer lock | Holes in the AAC track |
|---|---|---|---|
| 60 s | 0.08–0.25 s | 0.8 ms | 0 |
| 600 s | 1.3 s | 0.1 ms | 0 |

Video kept arriving throughout. A cap would need its own resync logic for
players that play AAC back to back, to save a second of one core after ten
silent minutes. Not worth it.

## Consequences

- Video no longer depends on the audio setup.
- Audio starts when the first video frame is encoded, so for the first
  fraction of a second of a recording there is no audio. Only clips that
  reach back to the start of the recording show it, and they stay in sync.
- A device that appears after the start is recorded only if its track was
  there at the start. A start before the devices are up, at login for
  example, records without them until recording is stopped and started.
- A user with a Bluetooth headset as default input gets no microphone track
  unless they opt in. That is only in the log so far.
- Not covered: if the default input **becomes** a Bluetooth device while
  recording, the stream follows it (#13) and the headset switches profile.
- The provider does not mark virtual inputs (noise suppression, for example)
  as default. With one as default and a Bluetooth headset connected, the
  microphone is left out although it may not be the headset's.

## Follow-ups (not decided here)

- Show a lost or left-out track on D-Bus and in the window.
- Try a missing track again when a device appears, and react to the default
  input becoming a Bluetooth one. Both need a device watch while recording.

## Alternatives considered

- **Only ignore audio errors on the bus** (#59): a source that fails or
  blocks while the pipeline changes state still fails or blocks video.
  Rejected.
- **Start the audio bins together with video:** the pipeline looks at locked
  children again while it finishes its own start, so a failing one failed
  video too (seen in tests). Rejected.
- **A pipeline per track:** separates them fully, but gives up ADR 0002's
  single pipeline and bus. Kept in reserve.
- **`node.linger`, so a source waits for a device:** `pipewiresrc` gives up
  after 30 s anyway. Rejected.
