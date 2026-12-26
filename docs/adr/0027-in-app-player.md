# 0027. Clips play in the window, through Qt Multimedia

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #125
- **Amends:** 0008 ("Playback")

## Context

ADR 0008 opens clips in the desktop's default player until the trim editor
(#21) brings a built-in one. #21 is out of scope for v1, so until then every
look at a clip leaves the app. Daniel decided on 2026-12-26 that clips play in
the app by default, with a small button for the default player.

Clips are MP4 with HEVC or H.264 video and AAC audio, in one track or in two
(ADRs 0003, 0020). Two ways to show them in Qt Quick:

- **Qt Multimedia** (`MediaPlayer`, `VideoOutput`): Qt's own player, with
  seeking, volume and track choice usable from QML. Its default backend is
  FFmpeg. New runtime packages: about 11 MB on Arch; FFmpeg itself is already
  there through `gst-libav`.
- **GStreamer with `qml6glsink`**: the library we already use, and a much
  smaller new package. Seeking, audio output, state and errors would be our
  own code, and the sink ties the window to OpenGL rendering.

Checked on 2026-12-26 (Qt 6.12.1, one 1080p60 HEVC clip, off-screen and
muted): Qt Multimedia decoded it through VA-API at about 60 frames per second,
and a seek to the middle worked.

## Decision

### The player
- Clips play through Qt Multimedia, with its FFmpeg backend.
- The player is a popup inside the main window, over the dimmed library, not a
  window of its own. It can fill the screen.
- Every play action in the library opens it, and playback starts at once.
- The player exists only while the popup is open. It runs in the window
  process (ADR 0015); the app process never loads Qt Multimedia.
- It reads the clip file directly, like the rest of the library (ADR 0009). No
  D-Bus API is added.

### The default player
- A small button in the popup opens the clip in the default player and pauses
  the popup.
- If the clip can't be played, the popup says why and offers the same button.

### Audio tracks
- Qt Multimedia plays one audio track at a time. Clips with separate tracks
  start with the first one and get a switch, labelled from the track titles
  (ADR 0007).
- We do not mix the tracks for playback.

### Dependencies
- `qt6-multimedia` and `qt6-multimedia-ffmpeg` become required packages.
  Debian: `qml6-module-qtmultimedia`. No new crate.

## To verify in the story (#125)

- **On screen:** smooth 1080p60 with sound in sync, in the window and in
  fullscreen. If decoded frames have to be copied through main memory, measure
  what that costs.
- **While recording:** playing a clip must not make the recording drop frames.
  Both use the GPU's video engine.
- **Debian:** trixie has Qt 6.8, not the 6.12 this was checked with.

## Consequences

- Looking at a clip no longer leaves the app, and the trim editor (#21) can
  build on the same player.
- **A clip played in the app is recorded like any other sound and picture** if
  recording is running, as with any player.
- With separate tracks, game and microphone can't be heard together in the
  popup. The default player may have the same limit.
- Two media stacks in one process: GStreamer for thumbnails, FFmpeg through Qt
  for playback. The window uses more memory while a clip plays; closing the
  window gives all of it back.
