# Dependencies

Every external crate and system dependency is listed here before it is added,
and is added only after the lead approves it.

## Crates

| Crate | Used by | Why | License | Approved |
|---|---|---|---|---|
| `criterion` 0.8 (dev, `default-features = false`, `cargo_bench_support`) | `crates/core` benchmarks only | Benchmarks for push, eviction and keyframe lookup (#7); de facto standard (95 M downloads / 90 days). Maintenance checked 2026-12-13: last release 2026-02-04, PRs merged up to 2026-11-24, but one active maintainer. | Apache-2.0 OR MIT | 2026-12-13 |
| `gstreamer` 0.25 | `crates/capture` | Pipelines, clock, segments / running time (ADR 0004) | MIT OR Apache-2.0 | 2026-12-13 |
| `gstreamer-app` 0.25 | `crates/capture` | `appsink`/`appsrc`: packets into the ring buffer and out to the muxer | MIT OR Apache-2.0 | 2026-12-13 |
| `ashpd` 0.14 (`default-features = false`, `async-io`, `screencast`) | `crates/capture` | ScreenCast portal, restore token, `Registry.Register` (ADR 0005) | MIT | 2026-12-13 |
| `toml` 1.2 (`default-features = false`, `std` + `parse`) | `crates/core` (config model, #16) | Parses `config.toml`. Used through `toml::de::DeTable`, which keeps byte spans of keys and values, so errors name the key and its line without serde. Pulls in `toml_parser`, `winnow`, `toml_datetime`, `serde_spanned` (not serde itself). Widely used: 1.29 B downloads, 382 M in 90 days. Maintenance checked 2026-12-13: last release 1.2.3 on 2026-11-25, PRs merged up to 2026-12-01 (toml-rs/toml). | MIT OR Apache-2.0 | 2026-12-13 (Daniel) |

## System packages

| Package | Used by | Why | Approved |
|---|---|---|---|
| `gstreamer`, `gst-plugins-base-libs` | `capture` (build, CI, runtime) | Core library; `appsink`, `appsrc`, `videorate`, test sources, `audioconvert` | 2026-12-13 |
| `gst-plugins-bad-libs` | `capture` (CI, runtime) | `h265parse` | 2026-12-13 |
| `gst-plugins-good` | `capture` (CI, runtime) | `aacparse`, `mp4mux` | 2026-12-13 |
| `gst-libav` | `capture` (CI, runtime) | `avenc_aac` (AAC encoder, FFmpeg) | 2026-12-13 |
| `gst-plugins-bad` (with `x265`, GPL-2.0-or-later) | `capture` (CI only) | `x265enc`: software HEVC encoder for tests, no GPU in CI | 2026-12-13 |
| `gst-plugin-va` | `capture` (runtime) | `vapostproc`, `vah265enc`: zero-copy VA-API encode | 2026-12-13 |
| `gst-plugin-pipewire` | `capture` (runtime) | `pipewiresrc` | 2026-12-13 |
