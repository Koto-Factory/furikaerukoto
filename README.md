# furikaerukoto

振り返ること ("looking back"): an instant-replay clipper for Linux.

The daemon keeps the last N seconds of your screen and audio in memory. Press one
hotkey and they are saved as a clip. Wayland only (xdg-desktop-portal), hardware
encoding through VA-API, no cloud.

**Status:** v0.1 (instant replay). It records, saves on a hotkey, the CLI or the
window, and starts at login. It has been tested on KDE Plasma 6 with an AMD GPU.
Other compositors and GPUs are untested. Known problems are listed in
[the v0.1 handover](docs/handover-v0.1.md#known-problems).

## Requirements

- Wayland with xdg-desktop-portal (ScreenCast and, for the hotkey, GlobalShortcuts).
  KDE Plasma 6 is the main target.
- PipeWire with WirePlumber.
- A VA-API GPU that encodes HEVC or H.264.
- GStreamer (developed and tested with 1.28) with `gst-plugins-base`, `-good`, `-bad`, `gst-libav`,
  `gst-plugin-va` and `gst-plugin-pipewire`.
- For the window (optional): Qt 6 and Kirigami.
- Rust (edition 2024) to build.

Package names for Arch are in [docs/dependencies.md](docs/dependencies.md).

## Install

```bash
scripts/install-user.sh
```

This builds a release, installs to `~/.local/bin`, and installs the `.desktop` file,
the systemd user unit and the D-Bus service. It enables the unit, which starts at your
next login. It doesn't start it now. To start it now:

```bash
systemctl --user start app-fyi.yoroi.Furikaerukoto.service
```

The first start shows the screen picker. Your choice is remembered (the portal's
restore token), so later starts don't ask again. To uninstall (config, state and clips
are kept):

```bash
scripts/install-user.sh --uninstall
```

## Usage

- **Hotkey:** `Ctrl+Shift+F9` saves a clip (it is the suggested shortcut; the desktop
  may ask you to confirm it or pick another). On KDE, change it in System Settings →
  Shortcuts → furikaerukoto. If your compositor has no GlobalShortcuts portal, bind
  `furikaerukoto save` to a key there.
- **CLI:**

  ```bash
  furikaerukoto save     # saves a clip and prints its path
  furikaerukoto status   # state, buffer length, memory use
  ```

  `save` starts the daemon if it isn't running; `status` never does.
- **Window:** "furikaerukoto" in the application menu shows the state and has a
  Save button.
- **Clips** go to `$XDG_VIDEOS_DIR/Clips` (usually `~/Videos/Clips`) as MP4 files:
  HEVC or H.264 video, plus one AAC track each for system audio and the microphone.
  A notification tells you when a clip is saved or saving fails.
- **Logs:** `journalctl --user -u app-fyi.yoroi.Furikaerukoto.service`.

## Configuration

`~/.config/furikaerukoto/config.toml` (or under `$XDG_CONFIG_HOME`). Every key is
optional; these are the defaults:

```toml
[buffer]
seconds = 60
# memory_cap_mb = 378    # default: bitrate × seconds × 1.25

[video]
codec = "hevc"           # or "h264"
resolution = "native"    # or e.g. "1920x1080" (scaled on the GPU)
framerate = 60
bitrate_kbps = 40000

[audio]
system = true
microphone = true

[clips]
# directory = "/home/you/Videos/Clips"

[notifications]
enabled = true
```

The daemon reads the config at start. Restart it after a change. An invalid file
puts the daemon in `error`, and `furikaerukoto status` shows the key and line.

## Layout

| Path | Purpose |
|---|---|
| `crates/core` | Pure logic: ring buffer, clip selection, sync model, config. No I/O. |
| `crates/capture` | GStreamer capture, encode and remux pipelines; portals |
| `crates/daemon` | systemd user service, D-Bus API, notifications |
| `crates/cli` | `furikaerukoto` command-line client |
| `crates/ui` | Kirigami status window |
| `data/` | `.desktop`, systemd unit and D-Bus service templates |
| `docs/` | [Brief](docs/initial-brief.md), [ADRs](docs/adr/), [D-Bus API and behaviour](docs/dbus.md), [backlog](docs/backlog.md), [dependencies](docs/dependencies.md), [v0.1 handover](docs/handover-v0.1.md) |

## Development

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests use `videotestsrc`, `audiotestsrc` and software encoders, and run their own
D-Bus daemon: no portal, GPU or session bus is needed. See
[docs/dbus.md](docs/dbus.md#trying-it) for running a development build.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
