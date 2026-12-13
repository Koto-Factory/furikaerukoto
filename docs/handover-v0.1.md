# Handover: v0.1 (instant replay)

Written at the end of the v0.1 autopilot run (2026-12-13). The run log, with one comment
per merged PR, is issue #50. The board is "furikaerukoto v1" (project #12).

**In one sentence:** the whole v0.1 path is built, tested in CI against test sources
and reviewed. But no part of the finished product has been run on a real desktop
session yet. The manual checklist below is the real acceptance test.

## What was built

| Issue | What | PR |
|---|---|---|
| #48 | The daemon records for real: portal → PipeWire → VA-API encode → ring buffer, and `Save` remuxes to MP4. Stall and end-of-stream detection put it in `error`. | #52 |
| #14 | The ScreenCast restore token is kept in `$XDG_STATE_HOME/furikaerukoto/screencast-token` (0600), so the picker only shows on first start. | #56 |
| #18 | systemd user unit `app-fyi.yoroi.Furikaerukoto.service`, D-Bus activation through it, `scripts/install-user.sh`. | #57 |
| #11 | Global hotkey through the GlobalShortcuts portal (`Ctrl+Shift+F9` suggested), fallback `furikaerukoto save`. | #58 |
| #17 | Kirigami status window (cxx-qt), D-Bus only, theme layer. The menu entry opens it. | #54, #63 |
| #13 | System audio and microphone as separate AAC tracks that follow the default device; gaps filled, drift corrected at 10 ms. | #59 |
| #19 | Desktop notifications on save, save failure and capture stopping; `[notifications] enabled`. | #61 |

Built before the run (v0.1 groundwork, by PR): ring buffer and clip selection (PRs #37,
#39), config (#43), clip naming (#42), capture pipeline (#44), remux (#45), D-Bus service
(#46), CLI (#47).

## Decisions

| ADR | Decision |
|---|---|
| [0001](adr/0001-process-split-and-ipc.md) | Daemon, CLI and UI are separate processes; D-Bus `fyi.yoroi.Furikaerukoto1` |
| [0002](adr/0002-ring-buffer-and-keyframe-alignment.md) | Ring buffer of encoded packets; clips start on a keyframe; A/V drift < 1 AAC frame |
| [0003](adr/0003-container-format.md) | Plain MP4, index at the end (amended by 0007) |
| [0004](adr/0004-capture-timing-and-eviction-floor.md) | Running time, CFR, no B-frames, keep at least 2 keyframes |
| [0005](adr/0005-app-identity-and-daemon-launch.md) | `Registry.Register` is mandatory; the `.desktop` file must be installed |
| [0006](adr/0006-capture-starts-at-launch.md) | **Accepted in this run.** Capture starts at launch; a failure means `error` with no retry; only `Save` activates the daemon |
| [0007](adr/0007-audio-track-order.md) | **New in this run.** Tracks that are off or silent are left out; track titles (not order) are the contract |

Smaller decisions, recorded in PRs and `docs/dbus.md`:
- 10 s stall timeout (15 s for the first frame).
- `node.dont-reconnect=false` on the audio sources.
- `audiorate` tolerance 10 ms.
- Save failures are normal-urgency notifications, and capture stopping is critical.
- `.desktop` `Exec` is an absolute, quoted path: the portal rejects the app ID if GLib can't find the program.
- The unit uses `Requisite=graphical-session.target`.

## Measurements

The spike (`docs/spikes/0001-zero-copy-capture.md` on `spike/zero-copy-capture`)
measured the real pipeline. This run measured only what CI and the test sources can
show:

| What | Spike | v0.1 run |
|---|---|---|
| Save latency, 60 s 1080p60 | 82–137 ms | **not measured on hardware** (manual check) |
| Remux benchmark, 60 s 1440p60 40 Mbit/s + 2×AAC | — | 84 ms mean (main, idle machine); 220–235 ms during #52 with parallel builds running |
| Ring buffer push / evict / keyframe lookup | — | push 27 ns, evict one GOP 0.21 µs, evict whole window 10.4 µs, keyframe lookup 7 ns, select 68 ns |
| CPU, VCN, RSS | 4–8 % video + 5–7 % audio of one core, 439 MB RSS (60 s, 2 tracks) | not measured; same pipeline as the spike plus `audiorate` and optional GPU scaling |
| A/V drift over 60 s | < 1.2 ms | bounded at 10 ms by design; PipeWire timestamps measured within 0.05 ms of the sample count over 20 s |

Criterion's own comparisons showed no regression in any PR of the run (for example
"no change", p = 0.39, on #52). Absolute numbers on this machine depend heavily on load:
treat the 84 ms remux figure as the reference.

## Known problems

- **Nothing verified on a real session.** The portal, GPU encoding, hotkey, audio
  devices, login start and window are only covered by code review and test sources.
- **Pauses may stop capture** (#48 manual check). If a screen lock, DPMS, suspend or
  monitor unplug stops PipeWire frames for more than 10 s, the stall watchdog puts the
  daemon in `error`. ADR 0006 says there is no automatic retry, so you have to restart
  the unit. If this happens in practice, ADR 0006 needs revisiting.
- **Audio edge cases (#62):**
  - With no microphone at all, capture may fail to start.
  - A Bluetooth headset as default input is switched to its low-quality headset profile.
  - A long gap is filled in one burst.
- **An audio source error stops all capture** (ADR 0006, by design; restart the unit).
  Making it non-fatal was tried in #59 and reverted; it needs an ADR (noted on #62).
- **UI (#60):**
  - A hung (not dead) daemon freezes the window's state.
  - An unparsable reply makes the window re-read about once a second.
  - The config-path helper is duplicated.
- **Dependency approvals:** Qt 6, Kirigami, cxx-qt and the ashpd `global_shortcuts`
  feature were approved by the autopilot mandate ("autopilot" in
  `docs/dependencies.md`), not by Daniel individually. Please confirm.
- **History:** commit 98c2dfb on `main` (inside #52's merge) doesn't build on its own.
  This came from a branch rebuilt after a force-push was refused (logged in #50). The
  merge result is correct; only `git bisect` would notice.
- **Developed on** (spike and tests only): KDE Plasma 6.8, AMD RX 7600 XT with Mesa
  26.3 VA-API, PipeWire 1.6, GStreamer 1.28.

## Manual checklist

The checklist with exact commands is at the top of issue #50:
1. install
2. save
3. hotkey
4. notifications
5. window
6. restore token
7. login
8. audio devices
9. pauses

The autopilot made no changes to user state on the dev machine: no portal experiments,
no `kglobalshortcutsrc` or permission-store edits, and nothing installed into `~/.local`.

## Next steps

1. Run the manual checklist; file what breaks.
2. Decide on pauses (above) once the check shows what PipeWire does.
3. #62 and #60, then the backlog (#20–#28).
4. Confirm the dependency approvals.
5. Publish the `v0.1.0` draft release (tag and workspace version 0.1.0 are in place)
   after the manual checks pass.
