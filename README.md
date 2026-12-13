# furikaerukoto

振り返ること ("looking back"): an instant-replay clipper for Linux.

The daemon keeps the last N seconds of your screen and audio in memory. Press one
hotkey and they are saved as a clip. Wayland only (xdg-desktop-portal), hardware
encoding through VA-API, no cloud.

**Status:** early development. Nothing works yet.

## Layout

| Path | Purpose |
|---|---|
| `crates/core` | Pure logic: ring buffer, clip selection, sync model, config. No I/O. |
| `crates/capture` | GStreamer capture, encode and remux pipelines |
| `crates/daemon` | systemd user service, D-Bus API, portal sessions |
| `crates/cli` | `furikaerukoto` command-line client |
| `crates/ui` | Kirigami status and settings window |
| `docs/` | [Brief](docs/initial-brief.md), [ADRs](docs/adr/), [backlog](docs/backlog.md), [dependencies](docs/dependencies.md) |

## Development

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
