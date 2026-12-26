# 0025. The user chooses one of several wake phrases

- **Status:** Proposed
- **Date:** 2026-12-26
- **Issue:** #122
- **Amends:** 0024 (one phrase, one model address)
- **Builds on:** 0019 (settings), 0022 (compatible D-Bus additions)

## Context

ADR 0024 ships one phrase, "hey jarvis", with LiveKit's model. We now train
our own models and publish them in this repository, which is public, as
releases named `wakeword-models-x.x.x`. The asset names stay the same from
release to release. Users should choose a phrase and always see which models
they have and what is happening with them.

Checked on 2026-12-26 with `livekit-wakeword` 0.2.0, fed as the daemon does:

- Both models of `wakeword-models-0.0.1` load. Each needs 1.6 % of one core,
  the same as "hey jarvis" in the same test.
- Neither had a false hit on the 41 recordings of spike 0003 (other phrases,
  and one of ordinary speech).
- **Not known:** how well they hear their own phrase, and their false alarms
  per hour. There are no recordings of the new phrases yet.

## Decision

### Three models, built in
| ID | Phrase | Source |
|---|---|---|
| `hey_clip_that` | "hey clip that" (English) | `wakeword-models-0.0.1` |
| `video_aufzeichnen` | "video aufzeichnen" (German) | `wakeword-models-0.0.1` |
| `hey_jarvis` | "hey jarvis" (English) | LiveKit v2.2.0, unchanged |

- The list is in `core`: ID, phrase, language, address, size and SHA-256. The
  file name is the ID with `.onnx`.
- Address, size and checksum stay compiled in, as in ADR 0024. A new model
  release reaches users through an app update that changes these values. The
  app never looks for new models itself.

### One phrase at a time
- `[wake_phrase] model = "<ID>"` in `config.toml` says which. Without the key
  it is `hey_jarvis`, so existing setups behave as before. An unknown ID is a
  config error with key and line.
- Like `enabled`, it applies when recording next starts (ADR 0019). The daemon
  loads only this model, and never falls back to another one.
- The threshold of 0.5 and the 2 s cooldown apply to all three.

### Each model has its own state
- The settings page lists all three. Each is not downloaded, downloading,
  failed, update needed or downloaded, and has its own download, cancel and
  remove.
- "Update needed" means that a file is there but is not the expected one. This
  is the normal case after an app update with new models; a damaged file looks
  the same, and the same download fixes both. The old file stays until the
  new one is complete and checked.
- Only a downloaded model can be chosen. A download neither chooses a phrase
  nor turns the feature on. Removing the chosen model turns it off.

### D-Bus
- One new read-only property, `WakePhraseModel` (`s`): the ID of the model the
  daemon is listening with, empty unless `WakePhrase` is `listening`.
- The page needs it because the choice in the file and the loaded model differ
  until recording restarts. It calls a phrase "in use" only if the daemon
  reports it.

## Consequences

- After an app update with a new model, saving by voice stops working for that
  phrase until the user downloads the model again. The page says so, but
  nothing outside the window does.
- Every model release needs an app release. In return, a changed or replaced
  release asset is never loaded.
- Published `wakeword-models-*` releases must stay, unchanged: older app
  versions download from them.
- Up to 22 MB on disk with all three. CPU and memory while listening do not
  grow, because only one model is loaded.
- "video aufzeichnen" is ordinary German, so it may save clips nobody asked
  for. Both new phrases must be tested by voice before an app release.
- We distribute our own models, so their release needs a licence, and
  `docs/dependencies.md` an entry for each.

## Alternatives considered

- **All downloaded phrases at once:** no choice needed, but CPU and false
  alarms add up with each phrase. Rejected.
- **Ask GitHub for the newest model release:** no app update needed, but adds
  network use nobody asked for, and the checksum would come from the same
  place as the file. Rejected.
- **"hey clip that" as the default:** fits the app better, but would stop
  saving by voice for everyone who uses it today. Rejected.
- **Host "hey jarvis" ourselves too:** one source for all, but a new address
  brings users nothing while LiveKit's release is there. Rejected for now.
