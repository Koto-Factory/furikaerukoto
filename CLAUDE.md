# furikaerukoto: instructions for Claude Code

An instant-replay clipper for Linux (Wayland, KDE first). Daniel drives the project;
you write the code. These rules apply to every session.

## Start of every session

1. Read this file.
2. Check the GitHub Project board **"furikaerukoto v1"** (project #12, owner
   `Daniel-Fuerst`): `gh project item-list 12 --owner Daniel-Fuerst`.
3. Read the issue you were pointed to: its comments, linked PR and branch.
4. Summarize where it stands, propose the next step, and **wait for approval**.

Status lives on the board and in issues, not in this file.

## Approval gates (hard rule)

Do not start any of these without Daniel's explicit approval:

- creating or changing issues, labels or board items (except moving Status, below);
- writing code or scaffolding;
- adding a dependency (crate or system package); propose a `docs/dependencies.md`
  entry first;
- architectural decisions: write an ADR draft and wait;
- starting the next story, spike or milestone.

Approval is per step. If something contradicts reality or a command fails, stop and
say so; don't work around it silently. Never deviate from an accepted ADR: propose a
new ADR that supersedes or amends it.

After every milestone and spike, report: what was done, what was measured, what
surprised you, what you propose next. Then stop.

Be blunt and objective. Report problems and dead ends as they are.

## Where the truth lives

| What | Where |
|---|---|
| Original kickoff brief | `docs/initial-brief.md` (kept verbatim; ADRs override it) |
| How the system works today | `docs/architecture.md` |
| Decisions | `docs/adr/` |
| Spike reports | `docs/spikes/`; spike code stays on its `spike/*` branch |
| Dependencies | `docs/dependencies.md` |
| Backlog | `docs/backlog.md` and `backlog`-labelled issues |

Decisions that differ from the brief:

- D-Bus name and app ID: `fyi.yoroi.Furikaerukoto` (not `at.fuerst…`).
- Clips are plain MP4, index at the end (ADR 0003).
- Crate packages are `furikaerukoto-<name>` (a crate named `core` would shadow Rust's
  `core`); folders stay `crates/<name>`. The CLI binary is `furikaerukoto`.

## Process

- **Strict TDD** for all logic in `crates/core`: failing test first. `capture` is tested
  with `videotestsrc` / `audiotestsrc`; no portal or GPU in CI.
- **Stories** use `As a <role>, so I can <goal>, I want <capability>.` with acceptance
  criteria as a checklist. Spikes state question, time box and success criteria.
- **Branches:** `<action>/<topic>`, e.g. `feature/ring-buffer`, `fix/av-sync-drift`,
  `spike/…`, `adr/…`, `chore/…`. Never tool-generated names.
- **Commits** small and focused. PRs reference their issue (`Closes #N`).
- **Daniel merges PRs.** Never merge, and never enable auto-merge.
- Before a PR: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`. Benchmarks must not regress.

## Board Status

The board has no "Todo". Use: new → **Ready**; backlog → **Backlog**; work started →
**In progress**; PR open → **In review**; merged → **Done**. Moving Status for the issue
you are working on needs no extra approval. Add every new issue to the board.

## System safety

- Portal experiments change user state (KDE shortcuts in `~/.config/kglobalshortcutsrc`,
  portal permission store, restore tokens). Say what you will change before running
  them, and clean up only with Daniel's OK.
- A process launched from an app (IDE, Claude desktop) inherits that app's systemd scope,
  and the portal attributes it to that app's ID. See `docs/spikes/0001-zero-copy-capture.md`.
