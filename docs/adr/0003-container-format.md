# 0003. Container format

- **Status:** Accepted, amended by 0007 and 0020
- **Date:** 2026-12-13
- **Issue:** #5

## Context

Clips hold one video track (HEVC or H.264) and two audio tracks (system,
microphone). They must play in common Linux players, import into editors, and
be easy to share: the point of a replay clipper is posting the moment
somewhere. Saving must take well under a second. The brief allows fragmented
or faststart MP4, with Matroska as an internal format.

At save time **every packet is already in memory**: there is no live
recording that could be cut off mid-file. That changes the usual trade-offs.

## Decision

### Container: plain MP4, index at the end
- Neither fragmented nor faststart. Packets are written once, sequentially,
  and the index (`moov`) is appended at the end.
- Written to a temporary file in the target directory, then renamed into
  place. A crash never leaves a half-written clip under the final name.
- Muxed with GStreamer `mp4mux` from `appsrc`.

Why not the brief's two MP4 variants:
- **Faststart** moves the index to the front so playback can start before the
  download finishes. That only matters for streaming over a network. In
  GStreamer it writes a temporary file and copies it again, which doubles the
  I/O on the save path.
- **Fragmented MP4** protects against crashes during a long recording. We have
  none, and some editors handle fragmented files worse (slow seeking, missing
  duration).

### Internal format
- None. Packets stay in memory (ADR 0002). Matroska is not needed.

### Audio codec: AAC-LC
- 48 kHz stereo, 160 kbit/s per track, encoded with `avenc_aac`
  (gst-libav, FFmpeg's native encoder).
- **Opus** is better per bit, but Opus in MP4 is poorly supported by editors.
- **`fdkaacenc`** sounds better at low bitrates but the FDK license is widely
  considered GPL-incompatible. Not used.

### Tracks
- Track 1: video. Track 2: system audio. Track 3: microphone. The order is
  fixed and documented.
- Track titles ("System", "Microphone") are set as stream tags. **To verify in
  the spike (#6):** whether `mp4mux` writes them where players show them. If
  not, the fixed order is the contract.

## Consequences

- Fastest save path: one sequential write and a rename.
- Clips play and embed in browsers and chat apps (Discord, for example) and
  import into mainstream editors without conversion.
- A file is only valid after the index is written; acceptable, because it only
  appears under its final name after that.
- Many players and editors use only the first audio track by default; users
  must pick the microphone track explicitly.
- DaVinci Resolve's free Linux edition cannot decode AAC or H.264/HEVC (as of
  writing); clips need transcoding there. Outside our control.
- If AV1 (backlog #26) arrives, MP4 still fits.

## Alternatives considered

- **Matroska (`.mkv`):** more flexible (any codec, native track names,
  chapters, attachments, survives truncation). The lead prefers it, but
  browsers and chat apps don't embed it and Adobe Premiere doesn't import it,
  so every shared clip would need a remux first. Rejected for compatibility.
  A Matroska output option can be revisited later if needed.
- **Faststart MP4** and **fragmented MP4:** see above. Rejected.
