# 0002. Ring buffer of encoded packets and keyframe alignment

- **Status:** Accepted, amended by 0004
- **Date:** 2026-12-13
- **Issue:** #4

## Context

The daemon keeps the last N seconds (default 60) of screen and two audio
tracks. Saving must finish in well under a second without re-encoding, and
the clip must start on a video keyframe with audio in sync. Reference load:
1440p60 HEVC at 40 Mbit/s for 60 s ≈ 300 MB.

## Decision

### What is stored
- **Encoded packets**, not raw frames. Each packet holds: stream ID, PTS, DTS,
  duration, keyframe flag and the payload bytes.
- One buffer **per stream** (video, system audio, microphone). Streams are
  independent; selection joins them by timestamp.
- Codec headers (SPS/PPS/VPS, AAC config) are stored once per stream, not per
  packet, and kept until the caps change.

### Clock and timestamps
- One clock for everything: the GStreamer **system clock in monotonic mode**,
  forced on the pipeline with `use_clock()`. This stops `pipewiresrc` from
  supplying its own clock.
- All three streams run in **one pipeline**, so they share one base time.
- `core` stores timestamps as `u64` nanoseconds on that clock and never asks
  for the time itself: "now" is passed in. This keeps `core` pure and lets
  tests drive time.

### Eviction
- Video is evicted by **whole GOPs** from the front, so the buffer always
  begins on a keyframe.
- A GOP is dropped only when the next keyframe is still at or before
  `now − N`: the buffer always covers at least N seconds.
- **Memory cap** (config, default derived from bitrate × N × 1.25): if a push
  would exceed it, the oldest GOP is dropped even inside the window. The
  effective duration shrinks and `BufferedSeconds` reports it.
- Audio is evicted to the video buffer's first timestamp.
- Payloads live in a preallocated arena (or pooled `Vec<u8>`s) so the hot path
  does no allocation in steady state. The exact structure is chosen by
  benchmark in #7.

### Clip selection
- Start = the **last keyframe at or before `now − N`**; if none exists (buffer
  shorter than N), the oldest keyframe.
- End = the last complete packet at `now`.
- Audio: packets with PTS ≥ video start PTS. The gap is at most one AAC frame
  (≈ 21 ms at 48 kHz).
- A clip is therefore between N and N + GOP length long.

### GOP length
- Default **1 s** (60 frames at 60 fps), configurable.
- A shorter GOP costs bitrate at equal quality; a longer one makes the start
  less precise and the buffer coarser. 1 s matches common practice for replay
  buffers.

### Benchmarks (criterion, in #7)
- Push throughput per packet at 1440p60 rates.
- Eviction cost.
- Selection cost on a full 60 s buffer.
- Peak memory for 60 s at 40 Mbit/s against the 300 MB reference.

## Consequences

- Saving is a pure remux: copy selected packets into a muxer. No GPU work.
- Clip start precision depends on the GOP; true frame-accurate starts would
  need re-encoding the first GOP (backlog: trim editor).
- The memory cap can make clips shorter than configured under very high
  bitrates; this is surfaced, not hidden.
- Forcing the system clock means audio and video timestamps from PipeWire are
  converted, not trusted raw. The spike (#6) must confirm drift stays below one
  audio frame over 60 s.
