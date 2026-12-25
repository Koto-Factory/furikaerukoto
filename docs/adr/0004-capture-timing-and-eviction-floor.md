# 0004. Capture timing and eviction floor

- **Status:** Accepted, amended by 0023
- **Date:** 2026-12-13
- **Issue:** #33
- **Amends:** 0002

## Context

Spike #6 (`docs/spikes/0001-zero-copy-capture.md` on `spike/zero-copy-capture`)
built ADR 0002's ring buffer on the real pipeline and hit three problems that
0002 does not cover:

1. **Encoder timestamps are shifted by 1000 hours.** `vah265enc` (like every
   `GstVideoEncoder`) starts its output segment at 1000 h so DTS can never go
   negative. Audio has no such shift. Storing raw PTS made every audio packet
   look 1000 h old; all were evicted and the first clips had empty audio
   tracks, which `ffprobe` did not flag.
2. **KWin delivers frames only on screen change.** An idle desktop gave 53
   frames in 13 s. With a frame-counted GOP (`key-int-max=60`) that meant one
   keyframe in 13 s, so whole-GOP eviction could not run and the "1 s GOP" of
   0002 was not a time at all.
3. **0002 has no lower bound on what eviction keeps.** The memory cap may drop
   GOPs inside the window. OBS never lets its replay buffer go below
   2 keyframes; 0002 says nothing.

## Decision

### Timestamps are running time
- Every PTS and DTS is converted to **pipeline running time** with the
  sample's own segment (`segment.to_running_time()`) before it leaves
  `capture`. Raw buffer PTS is never stored.
- "Now", as passed into `core`, is running time as well: clock time minus the
  pipeline's base time, on the monotonic system clock of ADR 0002.
- `core` is unchanged in shape: `u64` nanoseconds, time passed in. It treats
  timestamps as opaque and only relies on them being comparable across
  streams, which running time guarantees inside one pipeline.
- A packet whose timestamp has no running time (before the segment start) is
  dropped and counted, not stored with a made-up time.

### Constant frame rate before the encoder
- The video branch is
  `pipewiresrc keepalive-time=1000 ! videorate skip-to-first=true ! …,framerate=F/1 ! vapostproc ! encoder`,
  as in the spike.
- `keepalive-time` makes `pipewiresrc` resend the last frame at least once a
  second on a static screen; `videorate` then fills the gap with duplicates
  (references to the same DMA-BUF, no copy). Together they produce a constant
  `F` fps stream whatever KWin does.
- The encoder's keyframe interval is set in frames as `F × GOP seconds`, so
  the GOP is a fixed time (default 1 s from 0002) and keyframes land on exact
  multiples of it.

### No B-frames
- The encoder runs with `b-frames=0`, so DTS = PTS for video. This keeps the
  running-time conversion of DTS well defined and the buffer ordering trivial.
  B-frames can come back with their own ADR if bitrate efficiency needs it.

### Eviction floor: 2 keyframes
- Eviction, by window or by memory cap, never leaves fewer than
  **2 keyframes** (two complete GOPs) in the video buffer.
- The floor wins over the memory cap: the cap may be exceeded by at most one
  GOP (≈ 5 MB at 40 Mbit/s and 1 s GOP). This is reported, not hidden.

### Pipeline restart
- Running time restarts at zero when the pipeline is rebuilt (stream lost,
  monitor change, caps change). On a restart the buffer is **flushed** and
  `BufferedSeconds` drops to 0. Splicing two pipeline lifetimes into one clip
  is not supported.

## Consequences

- Audio and video timestamps are comparable without per-stream offsets; the
  1000 h trap cannot recur through any encoder.
- Clips are constant frame rate, which editors prefer, and keyframe positions
  are predictable.
- A static screen still costs the full CBR bitrate and the full encoder load:
  the buffer is always as large as at full motion. Memory sizing in 0002
  already assumes this.
- After a static period of up to 1 s, `videorate` emits a burst of duplicates;
  packets reach the buffer late but with correct timestamps. Eviction and
  "now" must tolerate the newest packet being up to ~1 s behind the clock.
- A capture restart loses the buffer. Acceptable for v0.1; restarts are rare.
- With the floor, a clip is never shorter than one GOP, even under memory
  pressure.

## Alternatives considered

- **Store raw PTS and subtract a per-stream offset learned from the first
  packet:** fragile (which packet is "first" after eviction?) and wrong after
  segment changes. Rejected.
- **Keep VFR and force keyframes by time (`GstForceKeyUnit` every second):**
  keeps idle encoding cheap, but on a static screen there is no frame to turn
  into a keyframe, so the problem remains; and VFR clips are worse in editors.
  Rejected.
- **Floor of 1 keyframe:** 0002's window rule already keeps one; under the
  memory cap the single, still-growing newest GOP could be all that is left. Rejected in
  favour of OBS's 2.
