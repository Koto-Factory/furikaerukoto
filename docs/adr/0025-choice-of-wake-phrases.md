# 0025. The user chooses a wake phrase, and its model can be updated

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #122
- **Amends:** 0024 (one phrase, one model address, checksums built in)
- **Builds on:** 0019 (settings), 0022 (compatible D-Bus additions)

## Context

ADR 0024 ships one phrase, "hey jarvis", with LiveKit's model. We now train
our own models and publish them in this repository, which is public, as
releases tagged `wakeword-models-x.x.x`. The asset names stay the same from
release to release. Users should choose a phrase and always see which models
they have and what is happening with them.

Our first models are not great yet. Better ones will follow, and should reach
users without an app release.

Checked on 2026-12-26 with `livekit-wakeword` 0.2.0, fed as the daemon does:
both models of `wakeword-models-0.0.1` load, cost as much CPU as "hey jarvis",
and had no false hit on the 41 recordings of spike 0003, none of which has
their phrase. Daniel tested both by voice.

## Decision

### Three phrases
| ID | Phrase | Source |
|---|---|---|
| `hey_clip_that` | "hey clip that" (English) | our newest `wakeword-models-x.x.x` |
| `video_aufzeichnen` | "video aufzeichnen" (German) | our newest `wakeword-models-x.x.x` |
| `hey_jarvis` | "hey jarvis" (English) | LiveKit v2.2.0, pinned as before |

The list is in `core`. For our phrases it also has version 0.0.1 with size and
SHA-256, used when GitHub cannot be asked.

### One phrase at a time
- `[wake_phrase] model = "<ID>"` in `config.toml` says which. Without the key
  it is `hey_jarvis`, so existing setups behave as before. An unknown ID is a
  config error with key and line.
- Like `enabled`, it applies when recording next starts (ADR 0019). The daemon
  loads only this phrase's model and never falls back to another phrase.
- The threshold of 0.5 and the 2 s cooldown apply to all three.

### Looking for new models
- The window asks GitHub's API for this repository's releases and takes the
  highest version that has the phrase's file. Drafts and pre-releases do not
  count.
- It asks once per window, when the settings page is shown and one of our
  models is on this computer; before one of ours is downloaded; and on "check
  for updates". Someone who uses none of our models causes no request.
- It only says that there is an update. Nothing is downloaded without a click.
- A failed check says so and changes nothing. A download then takes the newest
  version known, at least the built-in one.
- The daemon and the CLI still never use the network.

### Checking the files
- Size and SHA-256 of a new model come from GitHub's API (`digest` of the
  asset), over TLS. The address is put together from our repository, the tag
  and the file name; it is never taken from the answer.
- One of our models is stored as `<ID>-<version>-<sha256>.onnx`, written to a
  temporary file and renamed once size and SHA-256 match. So version and
  checksum belong to the file and need no second one. "hey jarvis" keeps
  `hey_jarvis.onnx` and its built-in checksum.
- The daemon takes the newest file of the phrase whose content matches its
  checksum.
- An update deletes the old file only once the new one is in place. Until
  recording restarts, the daemon goes on with the model it has loaded.

### Each phrase has its own state
- The settings page lists all three, each with its state (not downloaded,
  downloading, failed, update available, downloaded), version, and its own
  download, update, cancel and remove.
- Only a downloaded phrase can be chosen. A download neither chooses a phrase
  nor turns the feature on. Removing the chosen one turns it off.

### D-Bus
- One new read-only property, `WakePhraseModel` (`s`): ID and version of the
  loaded model, for example `hey_clip_that-0.0.1`; empty unless `WakePhrase`
  is `listening`. The page needs it because the file's choice and the loaded
  model differ until recording restarts.

## Consequences

- A new model needs only a release with a higher version. App updates never
  make a downloaded model unusable.
- **Weaker protection than before:** the checksum of a new model comes from the
  same place as the file. It protects against damage, not against someone who
  can publish releases here. They could publish the app too.
- A model the app's engine cannot load would be offered as well. Test models
  with the released app before publishing them.
- GitHub sees the user's IP address at each check, also without a click if one
  of our models is installed. The page and the user guide say so.
- GitHub allows 60 such requests per hour and address; beyond that the check
  fails until later.
- An update is noticed only on the settings page.
- "video aufzeichnen" is ordinary German, so it may save clips nobody asked
  for.
- Our models have the project's licence, GPL-3.0-or-later.

## Alternatives considered

- **All downloaded phrases at once:** no choice needed, but CPU and false
  alarms add up with each phrase. Rejected.
- **Checksums built into the app:** safer, but every new model would need an
  app release. Rejected.
- **Signed models:** protects against a taken-over GitHub account, but needs a
  key to keep and a signing step per release. Not now.
- **Update without asking:** the user would not know why detection changed.
  Rejected.
- **"hey clip that" as the default:** fits the app better, but would stop
  saving by voice for everyone who uses it today. Rejected.
