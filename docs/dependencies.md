# Dependencies

Every external crate and system dependency is listed here before it is added,
and is added only after the lead approves it.

## Crates

| Crate | Used by | Why | License | Approved |
|---|---|---|---|---|
| `criterion` 0.8 (dev, `default-features = false`, `cargo_bench_support`) | `crates/core`, `crates/capture` benchmarks only | Benchmarks for push, eviction and keyframe lookup (#7) and save latency (#10); de facto standard (95 M downloads / 90 days). Maintenance checked 2026-12-13: last release 2026-02-04, PRs merged up to 2026-11-24, but one active maintainer. | Apache-2.0 OR MIT | 2026-12-13 |
| `gstreamer` 0.25 | `crates/capture` | Pipelines, clock, segments / running time (ADR 0004) | MIT OR Apache-2.0 | 2026-12-13 |
| `gstreamer-app` 0.25 | `crates/capture` | `appsink`/`appsrc`: packets into the ring buffer and out to the muxer | MIT OR Apache-2.0 | 2026-12-13 |
| `ashpd` 0.14 (`default-features = false`, `async-io`, `screencast`, `global_shortcuts`) | `crates/capture` | ScreenCast portal, restore token, `Registry.Register` (ADR 0005); GlobalShortcuts portal for the save hotkey (#11: feature added 2026-12-13, same crate, no new dependencies) | MIT | 2026-12-13; `global_shortcuts` 2026-12-13 (autopilot, #11) |
| `toml` 1.2 (`default-features = false`, `std` + `parse`) | `crates/core` (config model, #16) | Parses `config.toml`. Used through `toml::de::DeTable`, which keeps byte spans of keys and values, so errors name the key and its line without serde. Pulls in `toml_parser`, `winnow`, `toml_datetime`, `serde_spanned` (not serde itself). Widely used: 1.29 B downloads, 382 M in 90 days. Maintenance checked 2026-12-13: last release 1.2.3 on 2026-11-25, PRs merged up to 2026-12-01 (toml-rs/toml). | MIT OR Apache-2.0 | 2026-12-13 (Daniel) |
| `jiff` 1.1 (default features) | `crates/daemon` (`clip_files::local_now`) | Local wall-clock time for clip names (#15), with the system tz database (`/etc/localtime`, `/usr/share/zoneinfo`); std has no time zones and `libc::localtime_r` would need `unsafe`. Maintenance checked 2026-12-13: 1.1.1 released 2026-12-09, PRs merged up to 2026-12-12 (BurntSushi); 359 M downloads, 170 M in 90 days. On Linux it builds only `jiff` and `jiff-core`; the other lockfile entries are platform-specific or optional. | Unlicense OR MIT | 2026-12-13 (delegated, lead session) |
| `zbus` 6.6 (`default-features = false`, `default-rt`; daemon: `service`, plus `proxy` and `p2p` in dev; CLI: `proxy`) | `crates/daemon`, `crates/cli` | D-Bus service `fyi.yoroi.Furikaerukoto1` (ADR 0001, #41) and its CLI client (#12). `default-rt` is zbus's own runtime (`zruntime`, same project), the backend ashpd's `async-io` feature selects; no tokio. Checked 2026-12-13: 6.6.0 released 2026-11-30, PRs merged 2026-12-12; 136 M downloads (54 M / 90 days). Rechecked for the CLI on 2026-12-13: not archived, six releases since 2026-10-29, but 86 of the last 100 commits are by one maintainer (zeenix). | MIT | 2026-12-13; CLI 2026-12-13 (Daniel) |

## System packages

| Package | Used by | Why | Approved |
|---|---|---|---|
| `gstreamer`, `gst-plugins-base-libs` | `capture`, `daemon` (build, CI, runtime) | Core library; `appsink`, `appsrc`, `videorate`, `videoscale`, test sources, `audioconvert` | 2026-12-13 |
| `gst-plugins-bad-libs` | `capture` (CI, runtime) | `h265parse`, `h264parse` | 2026-12-13 |
| `gst-plugins-good` | `capture` (CI, runtime) | `aacparse`, `mp4mux` | 2026-12-13 |
| `gst-libav` | `capture` (CI, runtime) | `avenc_aac` (AAC encoder, FFmpeg) | 2026-12-13 |
| `gst-plugins-bad` (with `x265`, GPL-2.0-or-later, and `openh264`, BSD-2-Clause) | `capture` (CI only) | `x265enc` and `openh264enc`: software HEVC and H.264 encoders for tests, no GPU in CI. `openh264` is a hard dependency of Arch's `gst-plugins-bad`, so CI needs no new package (#48, 2026-12-13). | 2026-12-13 |
| `gst-plugin-va` | `capture` (runtime) | `vapostproc`, `vah265enc`, `vah264enc`: zero-copy VA-API scale and encode | 2026-12-13 |
| `gst-plugin-pipewire` | `capture` (runtime) | `pipewiresrc` | 2026-12-13 |
| `dbus` (test only) | `crates/daemon` tests | `dbus-daemon` for a private test bus, so D-Bus tests never touch the real session bus (#41). Installed in CI. | 2026-12-13 |
