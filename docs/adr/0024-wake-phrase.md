# 0024. A wake phrase saves a clip; its model is downloaded on request

- **Status:** Accepted, amended by 0025
- **Date:** 2026-12-25
- **Issue:** #110
- **Builds on:** 0019 (settings), 0021 (audio never stops video), 0022 (tap
  point, compatible D-Bus additions)

## Context

A clip should be saved by voice (#110). The user must switch it on, and must
first download the model in the window. Spike 0003 measured the engines:
LiveKit WakeWord caught 17 of 20 takes, sherpa-onnx at most half.

furikaerukoto has never used the network. This is the first time it does.

## Decision

### Engine and phrase
- `livekit-wakeword` with LiveKit's ready-made **"hey jarvis"** model, at its
  calibrated threshold of 0.5. An own phrase is a later story; it would change
  the model, not this design.

### Listening is part of the daemon
- The daemon taps the microphone ahead of the mixer and detects on a thread
  of its own. The queue is bounded; when the detector is behind, audio is
  dropped. Nothing about it can delay or stop the capture (ADR 0021).
- A detection does what the hotkey does, with the same signals. Detections
  within 2 s of the last one are ignored.
- It listens to the microphone the recording uses. Without one there is no
  listening; the microphone is never opened just for this.
- Any failure turns listening off until the next start, with a log line.

### Off by default
- `[wake_phrase] enabled = false` in `config.toml`. It applies when recording
  next starts (ADR 0019). While off, no model is loaded and no audio is
  tapped.
- Enabled without a usable model: recording runs as normal, without
  listening.

### The window downloads the model
- Only after a click on "download", from the pinned address
  `github.com/livekit/livekit-wakeword/releases/download/v2.2.0/hey_jarvis.onnx`
  (7.4 MB). Address, size and SHA-256 are compiled in. The packages do not
  contain it.
- Qt Network does it: progress, cancel, TLS and redirects are built in, and
  it belongs to `qt6-base`, which we already require. The daemon and the CLI
  never use the network.
- It goes to `$XDG_DATA_HOME/furikaerukoto/models/hey_jarvis.onnx`: first a
  temporary file, renamed only once size and SHA-256 match. The daemon checks
  the SHA-256 again before loading it.
- SHA-256 comes from GLib, through the `gstreamer` crate we already use.
- "Remove" deletes the file and switches the feature off. A download never
  switches it on.

### D-Bus
- One new read-only property, `WakePhrase` (`s`): `off`, `listening`,
  `no_model`, `no_microphone`, `bluetooth` or `failed`. It is `off` while
  not recording. The settings page shows why it is not listening.

## Consequences

- The daemon grows from 5.4 MB to about 20 MB for everyone, also with the
  feature off, and builds take longer (91 more crates). Memory and CPU are
  paid only while listening: about 40 MB and 4 % of one core.
- GitHub sees the user's IP address when the model is downloaded. The page
  says where it comes from. No audio leaves the computer.
- If LiveKit removes the release, new downloads fail; installed models keep
  working. We would then host a copy, which the licence (Apache-2.0) allows.
- The phrase is audible at the end of the clip.
- Whispering is unreliable. False alarms per hour and game sound from
  speakers are not measured; both are checked by hand before a release.
- We depend on a release candidate of `ort` through `livekit-wakeword`.

## Alternatives considered

- **sherpa-onnx:** any phrase without training, but missed too much, and its
  C++ library is downloaded during the build. Rejected.
- **A separate listening process or optional package:** keeps the daemon
  small, but needs its own microphone stream, lifecycle and IPC. Rejected for
  now; the size is the only gain.
- **Model in the package:** no network use, but 7.4 MB for everyone, and the
  user is not asked. Rejected (#110).
- **The daemon downloads:** needs an HTTP and TLS crate and progress over
  D-Bus. Rejected.
- **Mirror the model ourselves:** the repository is private, so it would need
  a public place. Not needed while LiveKit's release is there.
