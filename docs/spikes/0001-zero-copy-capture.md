# Spike 0001: portal → PipeWire → VA-API HEVC → file, zero-copy

- **Issue:** #6
- **Date:** 2026-12-13
- **Branch:** `spike/zero-copy-capture` (prototype in `spike/`, never merged)
- **Dev system:** RX 7600 XT (Navi 33), Mesa 26.3.2, GStreamer 1.28.9, PipeWire 1.6.12,
  xdg-desktop-portal 1.22.1 + KDE 6.8.4, kernel 7.3.8-cachyos. Two 1920×1080@165 monitors.

## Question

Does portal → PipeWire → VA-API HEVC → file work on the dev system, with zero-copy and
acceptable cost?

## Answer

**Yes.** Frames stay in GPU memory from KWin to the encoder. The whole pipeline costs
about 4–8 % of one CPU core for video, plus about 5–7 % for two AAC audio tracks. A 60 s
clip (≈ 300 MB) is saved in 80–140 ms. Recommendation: build v0.1 on this design, with
the ADR changes listed below.

## What was built

One binary (`spike/src/main.rs`, ~700 lines):

- `ashpd` ScreenCast (persist mode 2, restore token in a file) and GlobalShortcuts
  (`Ctrl+Shift+F9`).
- One GStreamer pipeline on the monotonic system clock:
  - **Video:** `pipewiresrc` → `video/x-raw(memory:DMABuf)` → `videorate` (constant 60 fps)
    → `vapostproc` → `VAMemory NV12` → `vah265enc` (CBR 40 Mbit/s, 1 s GOP, no B-frames)
    → `h265parse` → `appsink`
  - **Audio:** two `pipewiresrc` (default sink monitor, default mic) → `avenc_aac`
    160 kbit/s → `appsink`
- In-memory ring of encoded packets, GOP-aligned eviction (ADR 0002).
- Save: snapshot of refcounted buffers under a lock, then a thread with
  `appsrc` ×3 → `mp4mux` → temp file → rename (ADR 0003).
- One-second sampler: CPU of our process, `kwin_wayland`, `pipewire` and the portal from
  `/proc`, RSS, GPU and VCN (encoder) busy % from amdgpu sysfs.

## Zero-copy: confirmed

How it was checked: the negotiated caps on every pad after start (logged by the prototype):

```
vsrc.src:        video/x-raw(memory:DMABuf), drm-format=AR24:0x0200000018601b04, 1920x1080
videorate0.src:  video/x-raw(memory:DMABuf), drm-format=AR24:0x0200000018601b04
vapostproc0.src: video/x-raw(memory:VAMemory), NV12
venc.src:        video/x-h265
```

- KWin offers ARGB DMA-BUFs with modifier `0x0200000018601b04`. That is the one RGB modifier
  `vapostproc` imports on this GPU, so the colour conversion runs on the GPU and the NV12
  surface goes straight to the encoder.
- The capsfilter requires `memory:DMABuf`, so the pipeline would fail rather than fall
  back silently.
- Control run (`--copy`, system-memory caps): KWin then reads frames back to RAM and
  `vapostproc` uploads them. Our CPU rose from 4.3 % to 16.5 % of one core, KWin from
  about 9 % to 21 % (idle desktop), and from 7.7 % to 15.8 % / 14.4 % in game.
- Native 2560×1440 (KDE virtual screen sized to 1440p in the portal dialog) negotiates the
  same DMA-BUF path.

## Measurements

CPU is % of one core, averaged over the run after a 5 s warm-up. GPU and VCN are amdgpu
`gpu_busy_percent` and `vcn_busy_percent`. RAM is peak RSS of the process.

### Idle desktop, 1080p60, 40 Mbit/s CBR

| Run | Our CPU | KWin CPU | GPU | VCN | Peak RSS | Buffer |
|---|---|---|---|---|---|---|
| Zero-copy, 2 audio tracks, 60 s | 11.2 % | 8.8 % | 7.9 % | 47 % | 439 MB | 301 MB / 60.2 s |
| Zero-copy, no audio | 4.3 % | 17.9 %¹ | 9.9 % | 48 % | 171 MB | 94 MB / 20 s |
| CPU copy (control) | 16.5 % | 21.5 % | 12.0 % | 40 % | 210 MB | 88 MB / 19 s |

¹ KWin CPU is noisy on an idle desktop (cursor, other windows).

### In game (GPU-bound game on DP-1, 60 s buffer)

| Run | Our CPU (max) | KWin CPU | GPU | VCN | Peak RSS | Your FPS |
|---|---|---|---|---|---|---|
| Game only | — | — | 83.2 % | 20 %² | — | 70 (300 in menu) |
| 1080p60 capture | 7.7 % (24) | 7.7 % | 90.1 % | 66 % | 459 MB | 80 |
| 1440p60 (1080p capture, GPU upscale) | 6.7 % (20) | 6.7 % | 99.9 % | 68 % | 459 MB | 80 |
| 1080p60 CPU copy (control) | 15.8 % (19) | 14.4 % | 92.8 % | 66 % | 279 MB | 70 |

² VCN was busy without capture; the cause is unknown (possibly the game's video playback).

### Native 1440p60 (virtual screen, no game input, 20 s buffer)

| Our CPU | KWin CPU | GPU | VCN (max) | Peak RSS |
|---|---|---|---|---|
| 6.2 % | 5.9 % | 73.9 % | 43 % (59) | 233 MB |

### Save latency (trigger received → file renamed into place)

| Clip | Size | Trigger → file |
|---|---|---|
| 60 s, 1080p60, idle | 300.7 MB | 82 ms |
| 60 s, 1080p60, in game (timer) | 308.4 MB | 117–118 ms |
| 60 s, 1080p60, in game (hotkey) | 304.7 MB | 137 ms |
| 6 s, in game (hotkey) | 28.2 MB | 16 ms |
| 21 s, native 1440p | 101.2 MB | 48 ms |

- The buffer snapshot under the lock takes < 0.3 ms; capture never stalls during a save.
- These times are until `rename()`. The data is in the page cache, not yet on disk (no
  `fsync`). An HDD target was not tested.
- Hotkey press → portal signal could not be measured: KDE sends `Activated` with
  timestamp 0.

### A/V sync (60 s in-game clip)

| Track | Packets | First packet | Timestamp span vs sample count | Max gap |
|---|---|---|---|---|
| Video | 3640 | 0.0 ms | +0.0 ms | 16.7 ms |
| System | 2843 | 1.5 ms | +0.1 ms | 21.4 ms |
| Microphone | 2843 | 16.7 ms | −1.2 ms | 21.4 ms |

Drift over 60 s is under 1.2 ms, below one AAC frame (21.3 ms), with no gaps. This checks
timestamps against sample counts. The absolute offset between what is heard and what is
seen (capture latency) needs a clap test and was not measured.

## Portal behaviour

- **Restore token:** a second process restored the session with no dialog in 7 ms. KDE
  returned the **same** token every time; it was not single-use. Storing whatever comes
  back (ADR 0001) is still correct. **Not tested: survival across a reboot.**
- **GlobalShortcuts:** bound without a dialog on later runs.
- **App ID:**
  - Without registration, the portal took the app ID from the **launching process's
    cgroup**: the prototype ran inside `app-com.anthropic.Claude-….scope`, so its shortcut
    landed under `[com.anthropic.Claude]` in `kglobalshortcutsrc`. A daemon started from
    a terminal or IDE would inherit that app's ID the same way.
  - `org.freedesktop.host.portal.Registry.Register("fyi.yoroi.Furikaerukoto")` failed:
    *App info not found*. The portal only accepts an ID with an installed `.desktop` file.
  - Not tested yet: registration with a `.desktop` file installed, and a systemd unit named
    `app-fyi.yoroi.Furikaerukoto….service`.
- **Virtual screen:** the KDE dialog lets the user choose the virtual screen's size; the
  API itself has no size parameter.

## Clip file

- `ffprobe`: HEVC `hvc1` at exactly 60 fps, AAC ×2, all tracks starting at 0, keyframes at
  every whole second.
- Track titles **Video / System / Microphone** are written by `mp4mux` when a tag event is
  sent before the first buffer (ADR 0003's open question: answered).

## Surprises

1. **KWin delivers frames only on screen change.** On an idle desktop the stream was 53
   frames in 13 s. With a frame-based GOP (`key-int-max=60`) that meant one keyframe in
   13 s, and the buffer could not evict. Fix: `videorate` to a constant 60 fps (duplicating
   DMA-BUF refs, no copy). Keyframes then land at exactly 1.000 s, and files are CFR,
   which editors prefer.
2. **Encoder timestamps are shifted by 1000 hours.** `vah265enc` (GstVideoEncoder) starts
   its segment at 1000 h so DTS can't go negative; audio has no such shift. Storing raw
   PTS made every audio packet look 1000 h old, and they were all evicted. The first clips
   had empty audio tracks, which `ffprobe` did not flag. Fix: convert every timestamp to
   running time with the sample's segment before storing.
3. **The app-ID problem is real and immediate** (see Portal behaviour).
4. **VCN load is high for 1080p60:** about 47 % idle and 66 % in game at 40 Mbit/s. There is
   headroom, but not for multiple streams or a much higher bitrate.
5. **Memory overhead beyond the buffer is about 130–150 MB** (RSS minus buffer bytes). Likely
   GStreamer/VA/Mesa mappings and FFmpeg's AAC encoder. Not yet broken down.

## Prior art

- **gpu-screen-recorder** (GPL-3.0-only; read, not copied):
  - Fixed-capacity ring of packets for all streams.
  - Save clones the ring with refcounts (O(1)) and muxes on a thread.
  - Clip starts at the first keyframe **after** `now − N`, so clips are ≤ N.
  - Each audio track is rebased to its first packet after the video keyframe.
  - Requires DMA-BUF from the portal.
  - Restore token stored in a plain file.
- **OBS replay buffer** (GPL-2.0-or-later):
  - Deque of encoded packets.
  - Eviction by time and size pops whole GOPs but never goes below 2 keyframes.
  - Save waits for the next packet after the hotkey.
  - Muxes in a separate `obs-ffmpeg-mux` process.
  - PipeWire: offers DMA-BUF with modifiers first, falls back to SHM, and renegotiates
    without a modifier when import fails.

## Proposed changes (for your decision; ADRs are not edited)

- **New ADR 0004, amending 0002:**
  - All stored timestamps are pipeline running time (segment-converted), not raw PTS.
  - Video is made constant-frame-rate before the encoder, so the GOP length is a time.
  - Eviction never drops below 2 keyframes (from OBS).
- **ADR 0001 follow-up:**
  - Ship and install `fyi.yoroi.Furikaerukoto.desktop`; register with the host Registry
    before any portal call.
  - Start the daemon in its own `app-fyi.yoroi.Furikaerukoto…` unit, never inheriting a
    launcher's scope.
  - Verify both in story #18 (systemd unit) and #14 (restore).
- **ADR 0003:** track titles work in MP4; the fixed track order remains as the fallback
  contract.
- **v0.1 stories, acceptance criteria to add:**
  - DMA-BUF modifier fallback (OBS-style renegotiation) for GPUs and compositors where
    import fails.
  - Restore after reboot (#14).
  - Default audio device switching (#13).

## Not answered

- Real FPS impact. Your readings (70 / 80 / 80 / 70) vary more between game scenes than
  capture could plausibly cost; that needs a repeatable built-in benchmark run with and
  without capture.
- Restore token after reboot.
- App ID with `.desktop` file and systemd unit naming.
- Absolute A/V offset (clap test).
- Save to HDD; behaviour with `fsync`.
