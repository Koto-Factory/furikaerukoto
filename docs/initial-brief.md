# furikaerukoto — Project Kickoff Brief

> 振り返ること — "looking back". A Medal-style instant-replay clipper for Linux.
> This file is the kickoff prompt for Claude Code. Save it in the repo as `docs/initial-brief.md`.

---

## 0. How you work on this project (read first)

You are building furikaerukoto with me (Daniel). I drive the project and you write the code. These rules apply to every session.

### Approval gates: hard rule
**Do not start any step without my explicit approval.** Before each step, propose it, then stop and wait for me. This applies to:
- creating or changing GitHub issues, labels or project items,
- writing code or scaffolding,
- adding dependencies,
- making architectural decisions (write an ADR draft and wait for my approval),
- moving to the next milestone.

At the end of every milestone and every spike, report back with:
- what was done,
- what was measured,
- what surprised you,
- what you propose next.

Then wait for me. If something in this brief is wrong or contradicts reality (for example, a library can't do what we assumed), stop and tell me. Do not work around it silently.

### Communication
Be blunt and objective. Report problems, risks and dead ends as they are. Don't soften them.

### Process
- **Strict TDD.** Write a failing test first, then make it pass, then refactor. Every piece of logic in `core` is test-driven.
- **Story-driven.** Every feature is a user story in this format:
  `As a <role>, so I can <goal>, I want <capability>.`
  Each story has acceptance criteria written as a checklist.
- **ADRs** for every architectural decision, in `docs/adr/NNNN-title.md` (context, decision, consequences).
- **Performance first.** Keep criterion benchmarks for hot paths. A benchmark regression is a failing build unless I accept it.
- **Branches:** `<action>/<topic>`, for example `feature/ring-buffer`, `spike/zero-copy-capture`, `fix/av-sync-drift`. Never use names like `agents/s011-xxx`.
- **Commits:** small and focused. PRs reference their issue (`Closes #N`).

### GitHub workflow (use the `gh` CLI)
- **Stories and spikes are GitHub Issues.** Use these labels: `story`, `spike`, `adr`, `bug`, `chore`, `backlog`. Issue bodies use the story format plus acceptance criteria. Spike issues state the question, the time box and the success criteria.
- **Kanban:** track all work on the GitHub Project **"furikaerukoto v1"**.
  - Find it with `gh project list --owner <owner>`. If it doesn't exist, or the `gh` token lacks the `project` scope (`gh auth refresh -s project`), stop and tell me. Do not create it yourself.
  - Add every issue to the project (`gh project item-add`).
  - Keep the Status field current: Todo → In Progress (when you start) → Done (when merged). Use `gh project item-edit`.
- **Definition of done** for an issue:
  - tests green, `cargo clippy -- -D warnings` clean, `cargo fmt` clean,
  - benchmarks not regressed,
  - docs/ADR updated,
  - PR merged,
  - board item set to Done.

---

## 1. Vision

When something cool happens in a game, I press one hotkey and the last N seconds are saved as a clip. This must be instant and reliable, with near-zero performance cost. The behaviour matches Medal's core feature, built natively for Linux.

### Non-goals (permanent)
- No Windows or macOS support. Linux only, forever. Use Linux-specific APIs freely and don't build platform abstraction layers.
- No X11. Wayland only, through xdg-desktop-portal.
- No cloud, accounts or upload. Clips are local files.
- No web technologies: no Electron, no web views, no npm.

---

## 2. Technology (decided)

| Area | Decision |
|---|---|
| Language | Rust (stable, edition 2024), cargo workspace |
| Media | GStreamer (`gstreamer-rs`) |
| Screen capture | xdg-desktop-portal ScreenCast → PipeWire (`pipewiresrc`). Persist the consent with a restore token (`persist_mode = 2`). Use `ashpd` for portal calls. |
| Encoding | VA-API hardware encoding (GStreamer `va` plugin). **HEVC by default**, H.264 as an option. Dev hardware is an AMD RX 7600 XT on Mesa. |
| Audio | PipeWire. Two separate tracks: **system audio** and **microphone**. |
| Container | MP4 (fragmented or faststart, decided in an ADR). Matroska is allowed as an internal format if it helps. |
| Processes | **Daemon + CLI + UI.** The daemon runs as a systemd user service. The CLI and UI are thin clients. |
| IPC | D-Bus via `zbus` (session bus, name `at.fuerst.Furikaerukoto` unless you have a good reason against it, in which case raise it) |
| Global hotkey | xdg-desktop-portal GlobalShortcuts. Fallback: the user binds `furikaerukoto save` in their compositor. |
| UI | Qt 6 + **Kirigami** through **cxx-qt** (QML). It will be heavily custom-styled later, so keep visuals behind a theme layer and don't hardcode styles in components. |
| Config | TOML at `$XDG_CONFIG_HOME/furikaerukoto/config.toml` |
| Clip location | `$XDG_VIDEOS_DIR/Clips`, configurable |
| License | GPL-3.0-or-later |
| Dev system | CachyOS, KDE Plasma 6, Wayland |

---

## 3. Architecture

```
crates/
  core/      Pure logic. Ring buffer of encoded packets, clip window selection,
             keyframe alignment, timestamp/sync model, config model, file naming.
             NO GStreamer, NO I/O, NO D-Bus. 100% unit-testable.
  capture/   GStreamer pipelines: portal/PipeWire video + audio → VA-API encode →
             appsink → feeds packets into core's ring buffer. Save = remux packets
             to a file (no re-encode).
  daemon/    systemd user service. Owns portal sessions, pipelines, D-Bus API,
             global shortcut registration.
  cli/       `furikaerukoto save | status | start | stop | config`
  ui/        cxx-qt + Kirigami. Status and settings. Talks to the daemon over D-Bus only.
docs/
  initial-brief.md   (this file)
  adr/
  backlog.md         ideas that are out of scope for v1 but must not be lost
```

### Key rules
- `core` depends on nothing platform-specific. Test `capture` against GStreamer test sources (`videotestsrc`, `audiotestsrc`) so CI needs no portal or GPU.
- The ring buffer stores **encoded packets**, not raw frames. Saving is a remux and must finish in well under a second.
- A clip must start on a **keyframe**. GOP length decides how precise the start is. Decide the default (about 1 s) in an ADR.
- One monotonic clock is the source of truth for all A/V timestamps. Design A/V sync up front, not as a later fix.
- Size the buffer by duration and bitrate, cap its memory, and cover both with a benchmark. Reference point: 60 s at 1440p60 HEVC ≈ 40 Mbit/s ≈ 300 MB.

### Known risks (verify, don't assume)
1. **Zero-copy:** can PipeWire DMA-BUF frames reach the VA-API encoder without a CPU copy using current `pipewiresrc` and the `va` plugin? Performance depends on this.
2. **GlobalShortcuts portal** support differs between compositors. KDE is the primary target.
3. **Portal restore tokens** must survive daemon restarts and reboots without asking again.
4. **Prior art:** read `gpu-screen-recorder` (its replay mode especially) and the OBS replay buffer before the spike. Learn from their solutions and don't copy code where the licenses don't allow it.

---

## 4. Milestones

### Milestone 0: Setup (proposal only, then STOP)
Propose, and do not execute until I approve:
1. Repo scaffolding: the workspace layout above, `rust-toolchain.toml`, rustfmt/clippy config, license, README stub.
2. CI (GitHub Actions): fmt, clippy, tests, benchmarks (report only at first).
3. The initial set of GitHub issues (the spike plus the v0.1 stories below, refined), with labels, all added to the "furikaerukoto v1" project.
4. `docs/backlog.md` containing the items in section 5.
5. ADR drafts: 0001 process split and IPC, 0002 ring buffer of encoded packets and keyframe alignment, 0003 container format.

### Milestone 1: Spike: capture → encode → file (then STOP and report)
Question: does portal → PipeWire → VA-API HEVC → file work on the dev system, with zero-copy and acceptable cost?

Deliver:
- a throwaway prototype on a `spike/` branch,
- numbers: CPU %, GPU encode load, RAM, and latency from hotkey to finished file, at 1080p60 and 1440p60,
- whether zero-copy actually happens and how you verified it,
- a recommendation.

Do **not** start v0.1 until I've read the report.

### Milestone 2: v0.1: instant replay
Draft stories (refine them into issues):
- As a gamer, so I can capture moments I didn't plan for, I want the daemon to continuously keep the last N seconds (default 60) of screen and audio in memory.
- As a gamer, so I can save a moment without leaving the game, I want a global hotkey that saves the buffer as a clip.
- As a CLI user, so I can script and bind it anywhere, I want `furikaerukoto save` and `furikaerukoto status`.
- As a gamer, so I can mute my voice or the game later, I want system audio and mic as separate audio tracks.
- As a user, so I don't get asked every time, I want my screen selection remembered across restarts.
- As a user, so my clips are organized, I want clips saved to `$XDG_VIDEOS_DIR/Clips` with timestamp-based names.
- As a user, so I can tune quality and RAM use, I want buffer length, resolution, framerate, bitrate and codec (HEVC/H.264) in the config file.
- As a user, so I can see whether recording is active, I want a minimal Kirigami status/settings window.
- As a user, so it's always ready, I want a systemd user unit that starts the daemon at login.

---

## 5. Backlog (out of scope for v1; put in `docs/backlog.md` as `backlog`-labelled issues)
- Clip library: browse, play, rename, delete, thumbnails
- Trim/cut editor: in/out points, lossless cut on keyframes or re-encoded export
- Overlay and the flashy "clip saved" toast (layer-shell on KDE/Hyprland; investigate a Vulkan layer à la MangoHud for a real in-game overlay)
- Per-app game audio: capture only the game's PipeWire node
- Game detection and auto-tagging of clips (Proton/Steam process detection)
- Manual (non-replay) recording mode
- AV1 encoding option
- Custom visual theme (dark crimson/purple, clean minimal, technical-manual look)
- Packaging: AUR first

---

## 6. First action
Read this brief. Then reply with:
1. any questions, or anything in this brief you think is wrong,
2. your Milestone 0 proposal.

Then stop and wait for my approval.
