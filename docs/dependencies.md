# Dependencies

Every external crate and system dependency is listed here before it is added,
and is added only after the lead approves it.

## Crates

| Crate | Used by | Why | License | Approved |
|---|---|---|---|---|
| `criterion` 0.8 (dev, `default-features = false`, `cargo_bench_support`) | `crates/core`, `crates/capture` benchmarks only | Benchmarks for push, eviction and keyframe lookup (#7) and save latency (#10); de facto standard (95 M downloads / 90 days). Maintenance checked 2026-12-13: last release 2026-02-04, PRs merged up to 2026-11-24, but one active maintainer. | Apache-2.0 OR MIT | 2026-12-13 |
| `gstreamer` 0.25 | `crates/capture`; `crates/ui` (thumbnails, #69) | Pipelines, clock, segments / running time (ADR 0004). The window decodes one frame per clip for its thumbnail (`filesrc ! qtdemux ! decodebin ! videoconvert ! videoscale ! jpegenc ! appsink`); no ffmpegthumbnailer, to keep dependencies low. | MIT OR Apache-2.0 | 2026-12-13; UI use 2026-12-14 (Daniel, same crate and version, #69) |
| `gstreamer-app` 0.25 | `crates/capture`; `crates/ui` (thumbnails, #69) | `appsink`/`appsrc`: packets into the ring buffer and out to the muxer; in the window, `appsink` hands over the encoded thumbnail | MIT OR Apache-2.0 | 2026-12-13; UI use 2026-12-14 (Daniel, #69) |
| `ashpd` 0.14 (`default-features = false`, `async-io`, `screencast`, `global_shortcuts`) | `crates/capture` | ScreenCast portal, restore token, `Registry.Register` (ADR 0005); GlobalShortcuts portal for the save hotkey (#11: feature added 2026-12-13, same crate, no new dependencies) | MIT | 2026-12-13; `global_shortcuts` 2026-12-13 (autopilot, #11) |
| `toml` 1.2 (`default-features = false`, `std` + `parse`) | `crates/core` (config model, #16) | Parses `config.toml`. Used through `toml::de::DeTable`, which keeps byte spans of keys and values, so errors name the key and its line without serde. Pulls in `toml_parser`, `winnow`, `toml_datetime`, `serde_spanned` (not serde itself). Widely used: 1.29 B downloads, 382 M in 90 days. Maintenance checked 2026-12-13: last release 1.2.3 on 2026-11-25, PRs merged up to 2026-12-01 (toml-rs/toml). | MIT OR Apache-2.0 | 2026-12-13 (Daniel) |
| `toml_edit` 0.25 (`default-features = false`, `parse` + `display`) | `crates/core` (config edits, #96) | Changes one key in `config.toml` and keeps comments and order. Same repository as `toml` (toml-rs/toml). Its required crates (`indexmap`, `toml_datetime`, `toml_parser`, `toml_writer`, `winnow`) are already in `Cargo.lock`. Maintenance checked 2026-12-25: 0.25.22 released 2026-12-17, last PR merged the same day, not archived; 1.22 B downloads, 375 M in 90 days. | MIT OR Apache-2.0 | 2026-12-25 (Daniel) |
| `jiff` 1.1 (default features) | `crates/daemon` (`clip_files::local_now`); `crates/ui` (`time::today`, #67; `time::local_time`, clip save times, #69) | Local wall-clock time for clip names (#15), with the system tz database (`/etc/localtime`, `/usr/share/zoneinfo`); std has no time zones and `libc::localtime_r` would need `unsafe`. Maintenance checked 2026-12-13: 1.1.1 released 2026-12-09, PRs merged up to 2026-12-12 (BurntSushi); 359 M downloads, 170 M in 90 days. On Linux it builds only `jiff` and `jiff-core`; the other lockfile entries are platform-specific or optional. | Unlicense OR MIT | 2026-12-13 (delegated, lead session); UI use 2026-12-14 (same crate and version, #67) |
| `zbus` 6.6 (`default-features = false`, `default-rt`; daemon: `service`, plus `proxy` and `p2p` in dev; CLI: `proxy`; UI: `proxy` and `service`) | `crates/daemon`, `crates/cli`, `crates/ui` | D-Bus service `fyi.yoroi.Furikaerukoto1` (ADR 0001, #41) and its clients: the CLI (#12) and the UI (#17, same spec as the CLI; `service` since #83 for the app's `App1` and the window's `Window1`, ADR 0015). `default-rt` is zbus's own runtime (`zruntime`, same project), the backend ashpd's `async-io` feature selects; no tokio. Checked 2026-12-13: 6.6.0 released 2026-11-30, PRs merged 2026-12-12; 136 M downloads (54 M / 90 days). Rechecked for the CLI on 2026-12-13: not archived, six releases since 2026-10-29, but 86 of the last 100 commits are by one maintainer (zeenix). | MIT | 2026-12-13; CLI 2026-12-13 (Daniel) |
| `cxx-qt` 0.10, `cxx-qt-lib` 0.10 (`qt_gui`, `qt_qml`), `cxx-qt-build` 0.10 (build) | `crates/ui` | Rust ↔ Qt bridge for the window (#17; plain Qt Quick since ADR 0008): a `QObject` with properties for QML, `QGuiApplication`, `QQmlApplicationEngine`, `QUrl`; the build script runs moc and compiles the QML module into the binary. Transitive crates (lockfile, 2026-12-13): `cxx-qt-gen`, `cxx-qt-macro`, `qt-build-utils`, `cxx-build`, `cxx-gen`, `cxxbridge-flags`, `cxxbridge-macro`, `anyhow`, `clang-format`, `scratch`, `link-cplusplus`, `jobserver`, `semver`, `indoc`, `unicode-segmentation`, `thiserror` + `thiserror-impl` 1.0 (next to 2.0 already in the tree): MIT OR Apache-2.0; `unicode-width` 0.1 and 0.2 (two versions): MIT OR Apache-2.0; `codespan-reporting` 0.11 and 0.13 (two versions): Apache-2.0; `convert_case`, `which`, `strsim`: MIT; `termcolor`: Unlicense OR MIT; `foldhash`: Zlib. All GPL-3.0-or-later compatible. Maintenance checked 2026-12-13 (KDAB/cxx-qt): 0.10.0 released 2026-08-24, PRs merged up to 2026-12-10, not archived; 215 k downloads / 90 days; several active committers (KDAB staff plus outside contributors). | MIT OR Apache-2.0 | 2026-12-13 (autopilot, #17) |
| `cxx` 1.0 | `crates/ui` | Needed by code the `cxx_qt::bridge` macro generates (`UniquePtr`, FFI glue). Maintenance checked 2026-12-13 (dtolnay/cxx): 1.0.206 released 2026-12-10, PRs merged up to 2026-12-10, not archived; 14 M downloads / 90 days. One main maintainer (dtolnay). | MIT OR Apache-2.0 | 2026-12-13 (autopilot, #17) |
| `livekit-wakeword` 0.2 | `crates/capture` (wake phrase, #110) | Detects the wake phrase on the microphone (ADRs 0024 and 0025, spike 0003). Pure Rust through `ort-tract`; no native library. Builds 91 crates we do not have yet (`tract-*`, `ort` 2.0.0-rc.11, `ndarray`, `prost`, `resampler` and others) and makes the daemon about 15 MB larger. All of them can be used under MIT, Apache-2.0 (one with the LLVM exception, one also Unicode-3.0): GPL-3.0-or-later compatible. Checked 2026-12-25 (livekit/rust-sdks): 0.2.0 released 2026-11-13, not archived; young, 1.6 k downloads in 90 days. | Apache-2.0 | 2026-12-25 (Daniel, #110) |

## System packages

| Package | Used by | Why | Approved |
|---|---|---|---|
| `gstreamer`, `gst-plugins-base-libs` | `capture`, `daemon`, `ui` (build, CI, runtime) | Core library; `appsink`, `appsrc`, `videorate`, `videoscale`, `audiorate`, `audiomixer`, test sources, `audioconvert` | 2026-12-13 |
| `gst-plugins-bad-libs` | `capture` (CI, runtime) | `h265parse`, `h264parse` | 2026-12-13 |
| `gst-plugins-good` | `capture`, `ui` (CI, runtime) | `aacparse`, `mp4mux`; `qtdemux` and `jpegenc` for thumbnails (#69) | 2026-12-13 |
| `gst-libav` | `capture`, `ui` (CI, runtime) | `avenc_aac` (AAC encoder, FFmpeg); `avdec_h265`/`avdec_h264` decode thumbnail frames where VA-API cannot (and in CI) (#69) | 2026-12-13 |
| `gst-plugins-bad` (with `x265`, GPL-2.0-or-later, and `openh264`, BSD-2-Clause) | `capture` (CI only) | `x265enc` and `openh264enc`: software HEVC and H.264 encoders for tests, no GPU in CI. `openh264` is a hard dependency of Arch's `gst-plugins-bad`, so CI needs no new package (#48, 2026-12-13). | 2026-12-13 |
| `gst-plugins-ugly` (LGPL, with `x264`, GPL-2.0-or-later) | `capture` (CI; runtime optional) | `x264enc`: H.264 on the CPU when `encoder = "software"` is set, for GPUs without a video encoder. Without it only software mode fails, with an error that names the package. Debian: `gstreamer1.0-plugins-ugly`. | 2026-12-25 (Daniel, ADR 0023, #111) |
| `gst-plugin-va` | `capture`, `ui` (runtime) | `vapostproc`, `vah265enc`, `vah264enc`: VA-API scale and encode, zero-copy from importable DMA-BUFs, upload from shared memory otherwise (ADR 0017); `vah265dec`/`vah264dec` for thumbnail frames (#69) | 2026-12-13 |
| `gst-plugin-pipewire` | `capture` (runtime) | `pipewiresrc` | 2026-12-13 |
| `dbus` (test only) | `crates/daemon`, `crates/ui` tests | `dbus-daemon` for a private test bus, so D-Bus tests never touch the real session bus (#41). The UI tests give it an activation file to prove reads never start the daemon (#17). Installed in CI. | 2026-12-13 |
| `qt6-base`, `qt6-declarative` | `ui` (build, CI, runtime) | Qt 6 Core, Gui, Network (model downloads and the look for newer ones, ADRs 0024 and 0025), Qml and Quick (with `QtQuick.Controls.Basic`, `QtQuick.Effects`, `QtQuick.Shapes`, all in `qt6-declarative`), plus `qmake6`, `moc` and `qmlcachegen`, which `cxx-qt-build` runs. LGPL-3.0 (dynamically linked). Dev system: 6.12.1. | 2026-12-13 (autopilot, #17) |
| ~~`kirigami`~~ | removed 2026-12-14 | The window is plain Qt Quick (ADR 0008, #66); no longer installed in CI. | — |
| `qt6-multimedia`, `qt6-multimedia-ffmpeg` | `ui` (runtime; installed in CI) | Plays clips in the window: QML module `QtMultimedia` with its FFmpeg backend (ADR 0027, #125). About 11 MB installed; needs `ffmpeg`, which `gst-libav` already brings. Same release cycle as the rest of Qt. LGPL-3.0 (dynamically loaded). Debian: `qml6-module-qtmultimedia`, whose library brings the FFmpeg backend. Dev system: 6.12.1. | 2026-12-26 (Daniel, #125) |
| `layer-shell-qt` | `ui` (runtime; installed in CI) | QML module `org.kde.layershell`: the save popup is a layer-shell overlay at the top right of the active monitor, without focus (ADR 0008, #68). Loaded through a `Loader`, so the UI still runs without it (no popup then). Already required by `plasma-workspace`. GPL-2.0-or-later / LGPL-2.0-or-later (dynamically loaded QML plugin). Dev system: 6.8.4. | 2026-12-14 (Daniel) |
| `wayland` (`libwayland-client`, `wayland-client.h`) | `ui` (build, CI, runtime) | The popup process asks the compositor once at start whether it offers `zwlr_layer_shell_v1` (one registry roundtrip on its own event queue). Without it, layer-shell-qt only logs a warning and the overlay would open as an ordinary window (GNOME); layer-shell-qt has no API to tell (ADR 0008, 0013, #70). Linked directly; already a dependency of `qt6-base`, so nothing new is installed. MIT. Dev system: 1.26.0. | 2026-12-14 (Daniel, #70) |
| `wayland-protocols` (1.45 or newer), `wayland-scanner` (in `wayland`) | `ui` (build, CI) | The XML of `ext-background-effect-v1`, from which the build script generates the client code for the blur behind the save popup (ADR 0026, #124). Build time only. Older versions lack the protocol: the build warns and leaves the blur out. MIT. Dev system: 1.50. | 2026-12-26 (Daniel, #124) |
| `base-devel`, `git`, `cargo` (from `rust` or `rustup`) | `packaging/arch/PKGBUILD` (build) | `makepkg` and the compiler; `git archive` exports the checkout (ADR 0010). `rust` 1.100.1 in extra matches `rust-toolchain.toml`. | 2026-12-14 (Daniel, #28) |
| `namcap` | CI only | Lints the PKGBUILD (#28). GPL-2.0-or-later; Arch's own tool, in extra. | 2026-12-14 (Daniel, #28) |
| Debian: `build-essential`, `dpkg-dev`, `git`, `pkgconf`, `rustup`, `ca-certificates`, `libgstreamer1.0-dev`, `libgstreamer-plugins-base1.0-dev`, `libwayland-dev`, `wayland-protocols`, `qt6-base-dev`, `qt6-declarative-dev`, `qt6-declarative-dev-tools` | `packaging/debian/build-deb.sh` (build) | Debian's names for the build dependencies above, plus `dpkg-deb` and `dpkg-shlibdeps`. `rustup` because sid's `cargo` (1.99) is older than `rust-toolchain.toml` asks for. With `--docker` they are installed only in the container. | proposed 2026-12-25 |
| Debian: `gstreamer1.0-{libav,pipewire,plugins-bad,plugins-base,plugins-good}`, `qml6-module-*` for the QML imports, `qt6-wayland` | Debian package (runtime) | The runtime dependencies above under Debian's names; Debian splits Qt's QML modules and Wayland platform plugin into packages. Recommended only: `qml6-module-org-kde-layershell`, `pipewire`, `wireplumber`, `xdg-desktop-portal`, `va-driver-all`. | proposed 2026-12-25 |

## Downloaded on request

| File | Used by | Why | License | Approved |
|---|---|---|---|---|
| `hey_jarvis.onnx`, livekit/livekit-wakeword v2.2.0, 7,406,177 bytes, SHA-256 `8b554c50809888ac14f67fa21acc3bd85e58f5678ee4f2be5d0041f9a2e62843` | `crates/capture` (wake phrase, #110) | The "hey jarvis" model. The user downloads it in the window; it is not in the packages (ADR 0024). | Apache-2.0 | 2026-12-25 (Daniel, #110) |
| `hey_clip_that.onnx` and `video_aufzeichnen.onnx`, newest `wakeword-models-x.x.x` release of this repository; built in: 0.0.1, 7,406,180 bytes, SHA-256 `c94055ce7ae6a3b60b557aeb56b8da51fc52847210cdf8eb78f8083d071ffe2b`, and 7,406,184 bytes, SHA-256 `36cbe81174d177fcf88c8494eb9cd5bbdbc0f754e0c4715fb853c43ab7d6284b` | `crates/capture` (wake phrase, #122) | Our own models. The user downloads and updates them in the window; size and SHA-256 of newer ones come from GitHub's API (ADR 0025). | GPL-3.0-or-later, like the project | 2026-12-26 (Daniel, #122) |

## Training only

Tools for `scripts/train-wake-phrase`, which trains a wake phrase model on a
developer's PC. The app does not use them. The script installs them into
`~/.cache/furikaerukoto-training`, never globally.

| Tool | Why | License | Approved |
|---|---|---|---|
| `uv` 0.14.0 (GitHub release, SHA-256 pinned) | Installs Python 3.13 and the packages below without root | MIT OR Apache-2.0 | 2026-12-25 (Daniel) |
| Python 3.13 (python-build-standalone, through `uv`) | The trainer's Python; the system has 3.14 | PSF-2.0 | 2026-12-25 (Daniel) |
| `livekit-wakeword[train]` 2.2.0 (PyPI) | LiveKit's trainer: makes the voices through LiveKit Inference (paid), trains and exports the `.onnx` | Apache-2.0 | 2026-12-25 (Daniel) |
| PyTorch 2.14.1, ROCm 7.2 build (download.pytorch.org; CPU build with `--cpu`) | Runs the training on the AMD GPU | BSD-3-Clause | 2026-12-25 (Daniel) |

## AppImage build only

Tools for the AppImage spike (#165). Used only inside the build container,
never installed on the system. Both are pinned by version and SHA-256.

| Tool | Why | License | Approved |
|---|---|---|---|
| `appimagetool` 1.9.1 (GitHub release of AppImage/appimagetool, `appimagetool-x86_64.AppImage`, 15,092,216 bytes, SHA-256 `ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0`) | Packs a prepared folder into an AppImage. By default it downloads the latest runtime; `--runtime-file` gives it the pinned one below. Checked 2026-12-26: 1.9.1 released 2025-11-18, last commit 2026-11-06, not archived; two main maintainers. | MIT | 2026-12-26 (Daniel, #165) |
| `type2-runtime` 20251108 (GitHub release of AppImage/type2-runtime, `runtime-x86_64`, 944,632 bytes, SHA-256 `2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d`) | The start of every AppImage: mounts the contents and starts the app. **Becomes part of the file users download.** Statically linked, so users do not need libfuse2. Checked 2026-12-26: last commit 2026-10-19, last push 2026-12-08, not archived; same two main maintainers. | MIT; statically links musl, libfuse (LGPL-2), squashfuse, libzstd and zlib. Before a release, check what the LGPL asks for when we distribute it. | 2026-12-26 (Daniel, #165) |

## Bundled assets

| Asset | Used by | Why | License | Approved |
|---|---|---|---|---|
| M PLUS Rounded 1c (Regular, Medium, Bold, ExtraBold) and Mochiy Pop One, from github.com/google/fonts `ofl/` | `crates/ui/fonts/` (Qt resources) | The design concept's fonts (ADR 0008). Subset with fontTools to Latin, Latin-1/Extended-A, general punctuation, arrows, CJK punctuation, kana and fullwidth forms (about 140 KB each instead of 3.4–5.2 MB); other glyphs fall back to system fonts. Neither font declares a Reserved Font Name. | SIL OFL 1.1 (`crates/ui/fonts/OFL.txt`) | 2026-12-14 (Daniel) |
