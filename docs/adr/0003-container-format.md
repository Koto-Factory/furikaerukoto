# 0003. Container format

- **Status:** Accepted
- **Date:** 2026-12-13
- **Issue:** #5

## Context

Clips hold one video track (HEVC or H.264) and two audio tracks (system,
microphone). They must play in common Linux players and import into editors.
Saving must take well under a second. The brief named MP4 (fragmented or
faststart) as the clip format, with Matroska allowed internally.

At save time **every packet is already in memory**: there is no live
recording that could be cut off mid-file.

## Decision

### Container: Matroska (`.mkv`)
- Chosen by the lead for its flexibility, overriding the brief's MP4.
- Any codec we may add later fits without a format change: HEVC, H.264, AV1
  (backlog #26), AAC, Opus, FLAC, plus subtitles, chapters and attachments
  (for example markers or thumbnails for the clip library, backlog #20).
- Per-track names and languages are part of the format (`TrackName`,
  `Language`), so "System" and "Microphone" can be labelled properly.
- A truncated Matroska file stays playable up to the cut, unlike MP4 without
  its index.
- Muxed with GStreamer `matroskamux` from `appsrc`. Written to a temporary
  file in the target directory, then renamed into place, so a crash never
  leaves a half-written clip under the final name.

### Internal format
- None. Packets stay in memory (ADR 0002).

### Audio codec: AAC-LC
- 48 kHz stereo, 160 kbit/s per track, encoded with `avenc_aac`
  (gst-libav, FFmpeg's native encoder).
- **`fdkaacenc`** sounds better at low bitrates but the FDK license is widely
  considered GPL-incompatible. Not used.
- **Opus** is a real option now that the container is Matroska (it is the
  native pairing and needs only gst-plugins-base). AAC stays the default for
  editor compatibility; Opus can become a config option later.

### Tracks
- Track 1: video. Track 2: system audio. Track 3: microphone. The order is
  fixed and documented.
- Track names "System" and "Microphone" set from stream tags. **To verify in
  the spike (#6):** that `matroskamux` writes them as `TrackName`.

## Consequences

- One sequential write and a rename; save cost is the same as MP4.
- **Sharing gets harder.** Browsers and chat apps (Discord, for example) don't
  play or embed Matroska previews; MP4 uploads do. Users who share clips must
  remux to MP4 first (lossless, `ffmpeg -c copy`). A "share as MP4" export is
  a candidate backlog item.
- **Some editors import Matroska poorly or not at all** (Adobe Premiere does
  not; DaVinci Resolve's support depends on version). Kdenlive, Shotcut, OBS,
  mpv and VLC handle it well. DaVinci Resolve's free Linux edition also cannot
  decode AAC or H.264/HEVC at all, whatever the container.
- Many players use only the first audio track by default; users must pick the
  microphone track explicitly.
- This deviates from the brief, which said MP4. The brief stays unchanged as
  the original kickoff document; this ADR is the source of truth.

## Alternatives considered

- **Plain MP4, index at the end:** widest sharing and editor support; no room
  for future extras (chapters, attachments, Opus). Rejected by the lead.
- **Faststart MP4:** only helps network streaming; in GStreamer it writes the
  file a second time. Rejected.
- **Fragmented MP4:** protects long recordings against crashes, which we don't
  have; some editors seek slowly in it. Rejected.
