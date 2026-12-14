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
| `jiff` 1.1 (default features) | `crates/daemon` (`clip_files::local_now`); `crates/ui` (`time::today`, #67; `time::local_time`, clip save times, #69) | Local wall-clock time for clip names (#15), with the system tz database (`/etc/localtime`, `/usr/share/zoneinfo`); std has no time zones and `libc::localtime_r` would need `unsafe`. Maintenance checked 2026-12-13: 1.1.1 released 2026-12-09, PRs merged up to 2026-12-12 (BurntSushi); 359 M downloads, 170 M in 90 days. On Linux it builds only `jiff` and `jiff-core`; the other lockfile entries are platform-specific or optional. | Unlicense OR MIT | 2026-12-13 (delegated, lead session); UI use 2026-12-14 (same crate and version, #67) |
| `zbus` 6.6 (`default-features = false`, `default-rt`; daemon: `service`, plus `proxy` and `p2p` in dev; CLI: `proxy`) | `crates/daemon`, `crates/cli`, `crates/ui` | D-Bus service `fyi.yoroi.Furikaerukoto1` (ADR 0001, #41) and its clients: the CLI (#12) and the UI (#17, same spec as the CLI; `service` in dev for a fake daemon in tests). `default-rt` is zbus's own runtime (`zruntime`, same project), the backend ashpd's `async-io` feature selects; no tokio. Checked 2026-12-13: 6.6.0 released 2026-11-30, PRs merged 2026-12-12; 136 M downloads (54 M / 90 days). Rechecked for the CLI on 2026-12-13: not archived, six releases since 2026-10-29, but 86 of the last 100 commits are by one maintainer (zeenix). | MIT | 2026-12-13; CLI 2026-12-13 (Daniel) |
| `cxx-qt` 0.10, `cxx-qt-lib` 0.10 (`qt_gui`, `qt_qml`), `cxx-qt-build` 0.10 (build) | `crates/ui` | Rust ↔ Qt bridge for the window (#17; plain Qt Quick since ADR 0008): a `QObject` with properties for QML, `QGuiApplication`, `QQmlApplicationEngine`, `QUrl`; the build script runs moc and compiles the QML module into the binary. Transitive crates (lockfile, 2026-12-13): `cxx-qt-gen`, `cxx-qt-macro`, `qt-build-utils`, `cxx-build`, `cxx-gen`, `cxxbridge-flags`, `cxxbridge-macro`, `anyhow`, `clang-format`, `scratch`, `link-cplusplus`, `jobserver`, `semver`, `indoc`, `unicode-segmentation`, `thiserror` + `thiserror-impl` 1.0 (next to 2.0 already in the tree): MIT OR Apache-2.0; `unicode-width` 0.1 and 0.2 (two versions): MIT OR Apache-2.0; `codespan-reporting` 0.11 and 0.13 (two versions): Apache-2.0; `convert_case`, `which`, `strsim`: MIT; `termcolor`: Unlicense OR MIT; `foldhash`: Zlib. All GPL-3.0-or-later compatible. Maintenance checked 2026-12-13 (KDAB/cxx-qt): 0.10.0 released 2026-08-24, PRs merged up to 2026-12-10, not archived; 215 k downloads / 90 days; several active committers (KDAB staff plus outside contributors). | MIT OR Apache-2.0 | 2026-12-13 (autopilot, #17) |
| `cxx` 1.0 | `crates/ui` | Needed by code the `cxx_qt::bridge` macro generates (`UniquePtr`, FFI glue). Maintenance checked 2026-12-13 (dtolnay/cxx): 1.0.206 released 2026-12-10, PRs merged up to 2026-12-10, not archived; 14 M downloads / 90 days. One main maintainer (dtolnay). | MIT OR Apache-2.0 | 2026-12-13 (autopilot, #17) |

## System packages

| Package | Used by | Why | Approved |
|---|---|---|---|
| `gstreamer`, `gst-plugins-base-libs` | `capture`, `daemon` (build, CI, runtime) | Core library; `appsink`, `appsrc`, `videorate`, `videoscale`, `audiorate`, test sources, `audioconvert` | 2026-12-13 |
| `gst-plugins-bad-libs` | `capture` (CI, runtime) | `h265parse`, `h264parse` | 2026-12-13 |
| `gst-plugins-good` | `capture` (CI, runtime) | `aacparse`, `mp4mux` | 2026-12-13 |
| `gst-libav` | `capture` (CI, runtime) | `avenc_aac` (AAC encoder, FFmpeg) | 2026-12-13 |
| `gst-plugins-bad` (with `x265`, GPL-2.0-or-later, and `openh264`, BSD-2-Clause) | `capture` (CI only) | `x265enc` and `openh264enc`: software HEVC and H.264 encoders for tests, no GPU in CI. `openh264` is a hard dependency of Arch's `gst-plugins-bad`, so CI needs no new package (#48, 2026-12-13). | 2026-12-13 |
| `gst-plugin-va` | `capture` (runtime) | `vapostproc`, `vah265enc`, `vah264enc`: zero-copy VA-API scale and encode | 2026-12-13 |
| `gst-plugin-pipewire` | `capture` (runtime) | `pipewiresrc` | 2026-12-13 |
| `dbus` (test only) | `crates/daemon`, `crates/ui` tests | `dbus-daemon` for a private test bus, so D-Bus tests never touch the real session bus (#41). The UI tests give it an activation file to prove reads never start the daemon (#17). Installed in CI. | 2026-12-13 |
| `qt6-base`, `qt6-declarative` | `ui` (build, CI, runtime) | Qt 6 Core, Gui, Qml and Quick (with `QtQuick.Controls.Basic`, `QtQuick.Effects`, `QtQuick.Shapes`, all in `qt6-declarative`), plus `qmake6`, `moc` and `qmlcachegen`, which `cxx-qt-build` runs. LGPL-3.0 (dynamically linked). Dev system: 6.12.1. | 2026-12-13 (autopilot, #17) |
| ~~`kirigami`~~ | removed 2026-12-14 | The window is plain Qt Quick (ADR 0008, #66); no longer installed in CI. | — |
| `layer-shell-qt` | `ui` (runtime; installed in CI) | QML module `org.kde.layershell`: the save popup is a layer-shell overlay at the top right of the active monitor, without focus (ADR 0008, #68). Loaded through a `Loader`, so the UI still runs without it (no popup then). Already required by `plasma-workspace`. GPL-2.0-or-later / LGPL-2.0-or-later (dynamically loaded QML plugin). Dev system: 6.8.4. | 2026-12-14 (Daniel) |

## Bundled assets

| Asset | Used by | Why | License | Approved |
|---|---|---|---|---|
| M PLUS Rounded 1c (Regular, Medium, Bold, ExtraBold) and Mochiy Pop One, from github.com/google/fonts `ofl/` | `crates/ui/fonts/` (Qt resources) | The design concept's fonts (ADR 0008). Subset with fontTools to Latin, Latin-1/Extended-A, general punctuation, arrows, CJK punctuation, kana and fullwidth forms (about 140 KB each instead of 3.4–5.2 MB); other glyphs fall back to system fonts. Neither font declares a Reserved Font Name. | SIL OFL 1.1 (`crates/ui/fonts/OFL.txt`) | 2026-12-14 (Daniel) |
