<div align="center">

<img src="data/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg" width="112" alt="">

# furikaerukoto

**Instant replay for Linux.** Something great just happened? Press a hotkey and keep it.

[![Release](https://img.shields.io/github/v/release/Koto-Factory/furikaerukoto)](https://github.com/Koto-Factory/furikaerukoto/releases)
[![CI](https://github.com/Koto-Factory/furikaerukoto/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Koto-Factory/furikaerukoto/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

<img src="docs/design/screenshots/now-demo.png" width="820" alt="The furikaerukoto window: two minutes held in memory, waveforms of game and microphone, and buttons to save the last 30 seconds or everything">

</div>

furikaerukoto (振り返ること, "looking back") keeps the last minute of your screen and sound
in memory. Press `Ctrl+Shift+F9` and it becomes a clip in your videos folder. Until then,
no recording is written to disk, and nothing you record is ever uploaded.

It is built for Wayland, written in Rust, and made for encoding on your GPU, so it can stay
on while you play.

> [!IMPORTANT]
> **This project is built with heavy use of AI.** Nearly all of the code, tests and
> documentation is written by [Claude Code](https://claude.com/claude-code), Anthropic's
> coding agent. The maintainers set the direction, approve the design decisions and manually
> review every pull request before merging it. Even so, most of this is AI-written code, and
> reviews don't catch everything. The rules the AI works under are in [CLAUDE.md](CLAUDE.md).

## Features

- **Save after the fact:** the last 60 seconds by default, anything from 5 seconds to
  30 minutes if you like.
- **Light on your system:** frames go from the compositor to the GPU's encoder without
  passing through the CPU, where the driver allows it.
- **Clips that just play:** MP4 with HEVC or H.264 video and AAC sound.
- **Game and microphone:** mixed into one track, or a track each for editing.
- **Clip library:** thumbnails, play, rename, copy into a chat, move to trash or delete forever.
- **Out of the way:** lives in the tray, can start with your desktop, and confirms saves
  with a small popup over your game.
- **Save by voice (optional):** say "hey clip that", "video aufzeichnen" or "hey jarvis". Detection runs on your computer.
- **Scriptable:** a command-line client and a [D-Bus API](docs/dbus.md).

## Performance

A 60-second buffer at 1080p60, with system sound and microphone:

| | |
|---|---|
| CPU while recording | 7.7 % of one core in game, 11.2 % on an idle desktop |
| Saving a 60 s clip (300 MB) | 82 ms on an idle desktop, 117–137 ms in game |
| Audio/video drift over 60 s | under 1.2 ms |
| Replay buffer in memory | about 40 MB at the default 5 Mbit/s, about 300 MB at 40 Mbit/s |

<sub>Measured on a Radeon RX 7600 XT with KDE Plasma 6.8 at 40 Mbit/s HEVC, using the
prototype the capture pipeline is built on. The 40 MB figure is calculated from the bit
rate. The program itself needs memory on top of the buffer: about 140–150 MB in these runs.
Method and all numbers: [capture report](docs/spikes/0001-zero-copy-capture.md).</sub>

## Requirements

- A Wayland desktop with xdg-desktop-portal (ScreenCast, and GlobalShortcuts for the hotkey)
- PipeWire with WirePlumber
- A GPU that encodes HEVC or H.264 through VA-API

| | |
|---|---|
| **Tested** | KDE Plasma 6 and Cutefish, with an AMD GPU |
| **Not tested yet** | Other desktops, Intel GPUs, recording on Debian |
| **CPU encoding only** | NVIDIA cards, and GPUs that can't encode, such as the Radeon RX 6500 XT |

The GPU is the intended way. Encoding on the CPU is opt-in and costs game performance; stay
at 1920x1080 or below. See
[No video encoder in your GPU?](docs/guide.md#no-video-encoder-in-your-gpu)

## Install

Packages for Arch and Debian 13 are on the
[releases page](https://github.com/Koto-Factory/furikaerukoto/releases). Or build one:

**Arch Linux, CachyOS, EndeavourOS, …**

```bash
git clone https://github.com/Koto-Factory/furikaerukoto.git
cd furikaerukoto/packaging/arch
makepkg -si
```

**Debian 13** (builds in Docker, the package lands in `target/debian/trixie/`)

```bash
git clone https://github.com/Koto-Factory/furikaerukoto.git
cd furikaerukoto
packaging/debian/build-deb.sh --docker debian:trixie
```

Updating, other Debian releases and uninstalling are covered in the
[user guide](docs/guide.md#installing-in-detail).

## Getting started

1. Start **furikaerukoto** from the application menu and pick the screen to record. It
   remembers your choice; "change screen" on the "now" tab picks another one.
2. Play. It records for as long as it sits in the tray.
3. Press `Ctrl+Shift+F9`. The clip is in `~/Videos/Clips`.

Your desktop may ask you to confirm the hotkey; on KDE you can change it in System Settings →
Shortcuts. Without a GlobalShortcuts portal, bind `furikaerukoto save` to a key instead.

```bash
furikaerukoto save     # save a clip and print its path
furikaerukoto status   # state, buffer length, memory use
```

> [!NOTE]
> Clips include your microphone, so whoever you send one to hears it. Turn it off on the
> settings page, or set `microphone = false` under `[audio]`.

## Configuration

Use the settings page, or edit `~/.config/furikaerukoto/config.toml`. Every key is optional:

```toml
[buffer]
seconds = 120

[video]
codec = "h264"            # default: "hevc"
resolution = "1920x1080"  # default: "native"
bitrate_kbps = 20000      # default: 5000

[audio]
tracks = "separate"       # default: "mixed"

[appearance]
color_scheme = "forest"   # or "mono"; default: "indigo"
```

Changes apply when recording next starts, colours at once. All keys and their ranges are in the
[user guide](docs/guide.md#configuration).

## Documentation

- [User guide](docs/guide.md): settings, saving by voice, Bluetooth headsets, troubleshooting
- [D-Bus API](docs/dbus.md)
- [Architecture](docs/architecture.md): processes, lifetimes and files, for developers
- [Architecture decisions](docs/adr/)
- [Dependencies](docs/dependencies.md)

## Development

| Path | Purpose |
|---|---|
| `crates/core` | Ring buffer, clip selection, sync model, config. No I/O except reading config files. |
| `crates/capture` | GStreamer pipelines and portals |
| `crates/daemon` | Background service, D-Bus API, notifications |
| `crates/cli` | The `furikaerukoto` command |
| `crates/ui` | Qt Quick app: tray, window, save popup |

Building needs the Rust version in `rust-toolchain.toml`, GStreamer and Qt 6
([package names](docs/dependencies.md#system-packages)).

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-ui
```

The tests need no GPU, portal or session bus, but do need the software encoders in
`gst-plugins-bad` and `gst-plugins-ugly`, and `dbus-daemon`. `scripts/check-ui` opens the
window and the save popup without a display, fails on any QML warning and leaves pictures in
`target/check-ui`. To run a development build, see
[docs/architecture.md](docs/architecture.md#running-a-development-build).

Found a bug? [Open an issue](https://github.com/Koto-Factory/furikaerukoto/issues) with your
desktop, GPU and the output of `furikaerukoto status`.

## License

[GPL-3.0-or-later](LICENSE). The bundled fonts are under the
[SIL Open Font License](crates/ui/fonts/OFL.txt).
