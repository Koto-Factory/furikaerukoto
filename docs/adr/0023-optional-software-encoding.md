# 0023. Optional software encoding

- **Status:** Accepted
- **Date:** 2026-12-25
- **Issue:** none yet
- **Amends:** the brief's "VA-API hardware encoding" (section 2), 0017 (video
  chain)

## Context

Video is encoded only through VA-API. On a GPU without a video encoder nothing
can be recorded. Found on a Debian-based system with a Radeon RX 6500 XT
(Navi 24): the chip decodes video but has no encoder, `vainfo` lists no
encoding entry points, and the app stops with `cannot build capture pipeline:
no element "vah265enc"`. No driver or codec setting changes that. NVIDIA cards
(their VA-API driver only decodes) and most virtual machines end up in the
same place.

The pipeline can already be built with two software encoders, `x265enc` and
`openh264enc`, but only the tests use them.

A replay buffer encodes all the time, while a game runs. The question is what
that costs on the CPU, and whether it is good enough to offer.

### Measurements

2026-12-25, i5-13600K, limited to its six performance cores (12 threads).
Debian 13 container: GStreamer 1.26.2, x264 0.164, x265 4.1, OpenH264 2.6.
Synthetic, detailed, moving 60 fps picture (BGRx from RAM), 40 Mbit/s, one
keyframe per second, no B-frames. CPU is the mean of two 4 s runs, without the
cost of reading the frames, including the conversion to I420. "Max fps" is the
speed without a frame clock on 6 and on 4 cores. SSIM is against the source.

| Encoder | 1080p60: cores | max fps (6c / 4c) | SSIM | 1440p60: cores | max fps (6c / 4c) | SSIM |
|---|---|---|---|---|---|---|
| `vah265enc` (RX 7600 XT) | ~0 | 235 / 232 | 0.972 | 0.1 | 157 / 159 | 0.968 |
| `openh264enc`, low, 1 slice | 0.6 | 86 / 88 | 0.959 | 1.1 | **52 / 52** | 0.956 |
| `openh264enc`, low, 4 slices | 1.1 | 154 / 155 | 0.954 | 1.2 | 89 / 89 | 0.954 |
| `x264enc` ultrafast | 1.4 | 206 / 196 | 0.962 | 1.5 | 119 / 110 | 0.969 |
| `x264enc` superfast | 1.9 | 150 / 139 | 0.962 | 2.3 | 97 / 86 | 0.973 |
| `x264enc` veryfast | 2.5 | 113 / 105 | 0.978 | 3.2 | 78 / 69 | 0.974 |
| `x265enc` ultrafast | 2.2 | **25 / 25** | 0.978 | 3.3 | **18 / 18** | 0.974 |

Bold: cannot keep up with 60 fps. The GPU encoder used 30 of the 40 Mbit/s.
Today's test settings for `openh264enc` (medium, 1 slice) reach 72 and 45 fps.

Next to a synthetic load on the same 12 threads (busy loops, two runs each):
how much slower the load ran, and how long 4 s of video took.

| | 6 busy threads: load slower | video | 12 busy threads: load slower | video |
|---|---|---|---|---|
| 1080p60 `vah265enc` | 2–3 % | 4.0–4.3 s | 2 % | 4.1 s |
| 1080p60 `openh264enc`, 4 slices | 11–12 % | 4.0 s | 9–10 % | **4.4 s** |
| 1080p60 `x264enc` ultrafast | 9–12 % | 4.0 s | 10 % | 4.0 s |
| 1440p60 `vah265enc` | 1–2 % | 4.0 s | 2 % | 4.1 s |
| 1440p60 `openh264enc`, 4 slices | 17 % | 4.1 s | 10 % | **5.3–5.4 s** |
| 1440p60 `x264enc` ultrafast | 14–16 % | 4.0 s | 11 % | **4.6 s** |

What this says:

- 1080p60 is feasible: about one and a half cores, and roughly 10 % less CPU
  for everything else.
- 1440p60 works only while the CPU has room. With all threads busy, no
  software encoder kept up.
- HEVC in software (`x265enc`) is far too slow.

What it does not say: the effect on a real game's frame rate, the cost on an
older or smaller CPU (the 4-core column is still a fast 2022 CPU), or the cost
of getting frames from the compositor into system memory. ADR 0017 measured
the last one at 1080p60 as about 12 % of one core for us and the same again
for KWin.

## Decision

### An explicit setting, never a silent fallback
- New key `encoder` under `[video]` in `config.toml`:
  - `"gpu"` (default): VA-API, as today.
  - `"software"`: H.264 on the CPU.
- The daemon never switches by itself. Someone whose driver is broken should
  fix the driver, not lose 10 % of their CPU without knowing why.
- The settings page offers the choice and says what it costs.

### H.264 through `x264enc`
- `x264enc speed-preset=ultrafast tune=zerolatency`, no B-frames, keyframe
  interval and bitrate as for the GPU encoders.
- `codec` applies to the GPU only. Software is always H.264; the settings page
  shows that instead of the codec choice, and what the app reports is the
  codec really in use.
- Resolution and frame rate stay the user's. The settings page and README
  recommend 1920x1080 at most; nothing is scaled down behind the user's back.

### Frames in system memory
- In software mode the `PipeWire` source asks for system memory only
  (`video/x-raw`), converted on the CPU. The GPU path keeps ADR 0017's order.

### Say what is wrong
- If the chosen GPU encoder is missing, `LastError` says so in plain words,
  for example: `this GPU or its driver offers no HEVC encoder; try codec =
  "h264" or encoder = "software"`. This is useful even without the rest of
  this ADR.

### Dependencies (approved with this ADR)
- `x264enc` is in `gst-plugins-ugly` (Arch) / `gstreamer1.0-plugins-ugly`
  (Debian), LGPL, using x264 (GPL-2.0-or-later, compatible with ours).
- Optional: `optdepends` on Arch, `Suggests` on Debian. Without it, software
  mode fails with an error that names the package.

## To verify in the story

- **Falling behind:** what the pipeline does when the encoder is slower than
  the screen. It must drop frames and keep audio in sync, not build up delay
  or memory. If it cannot, this ADR is wrong as written and gets revised.
- **A real game** on the RX 6500 XT system at 1080p60: frame rate with
  recording off and on.
- **Compatibility:** saved clips play in browsers and chat apps, and
  thumbnails work.
- **Tests:** CI can cover software mode with test sources, without a GPU.

## Consequences

- Recording works on GPUs without an encoder, and on NVIDIA cards and in
  virtual machines as far as their CPU allows.
- It costs game performance there, all the time while recording is on. That is
  a poor match for "instant replay you forget about", hence opt-in.
- "Hardware encoding only" is no longer a property of the project. The README
  has to say that the GPU is the intended way.
- A second video path to test and support, with bug reports about frame drops
  that are really about slow CPUs.
- H.264 at `ultrafast` compresses worse than HEVC on the GPU. At the default
  40 Mbit/s that hardly shows; at low bitrates it will.

## Alternatives considered

- **Do nothing but improve the error message:** cheapest, and keeps the
  project's promise. Those machines stay unsupported. The right choice if they
  are not worth a second path.
- **`openh264enc`:** needs no new package, `gst-plugins-bad` has it on both
  distributions. But it falls behind earlier under load (4.4 s against 4.0 s
  at 1080p60), had the lower SSIM, and saves only about 0.3 cores. The
  fallback if the new dependency is not wanted; it then needs four slices.
- **`x264enc` superfast or veryfast:** better picture, but 0.5 to 1.7 more
  cores. Not worth it at 40 Mbit/s.
- **Automatic fallback to software:** works out of the box, but hides broken
  drivers and costs performance without asking. Rejected.
- **NVENC for NVIDIA cards:** the better answer for them, and compatible with
  this ADR, but it does nothing for the RX 6500 XT. A separate decision.
