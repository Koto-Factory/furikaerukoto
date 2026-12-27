# D-Bus interface

The daemon (`furikaerukoto-daemon`) is the only process that captures. The CLI
and the UI control it over the session bus through this interface
(ADR 0001).

This page is for clients. [architecture.md](architecture.md) has the rest: the
processes and how they start and end, the private bus names (`…App`, `…Window`
and `…Popup`), the recorder, the files, the packages, and the dev `.desktop`
entry for [a development build](architecture.md#running-a-development-build).

| | |
|---|---|
| Bus | session |
| Name | `fyi.yoroi.Furikaerukoto` |
| Object | `/fyi/yoroi/Furikaerukoto` |
| Interface | `fyi.yoroi.Furikaerukoto1` |

The major version is part of the interface name. A breaking change gets a new
interface (`…2`); additions to `…1` must stay compatible.

## Members

| Kind | Member | Type | Description |
|---|---|---|---|
| Method | `Save` | `() → s path` | Saves the buffer as a clip and returns its path. |
| Method | `SaveLast` | `(u seconds) → s path` | Saves only the last `seconds` of the buffer (ADR 0022). |
| Method | `LiveBuffer` | `() → a{sv}` | The setup in use and the loudness of the buffered audio (ADR 0022). Empty unless recording. |
| Method | `Start` | `() → ()` | Starts recording from `idle` or `error`; a no-op otherwise. Returns at once. |
| Method | `Stop` | `() → ()` | Stops recording, ends the screen cast and drops the buffer; a no-op while `idle`. |
| Method | `ChangeSource` | `() → ()` | Shows the desktop's picker for another screen to record (ADR 0029). Returns at once. |
| Property | `State` | `s` | `idle`, `starting`, `recording` or `error`. Read-only. |
| Property | `BufferedSeconds` | `d` | Span of the buffer in seconds. Read-only. |
| Property | `BufferedBytes` | `t` | Bytes held by the buffer. Read-only. |
| Property | `LastError` | `s` | Why `State` is `error`; empty otherwise. Read-only. |
| Property | `WakePhrase` | `s` | Whether the wake phrase is listened for, and why not; see below. Read-only. |
| Property | `WakePhraseModel` | `s` | The model it is listened for with; see below. Read-only. |
| Property | `Source` | `a{sv}` | The recorded screen; see below. Empty unless recording. Read-only. |
| Signal | `ClipSaved` | `(s path)` | A clip was saved and is in place at `path`. |
| Signal | `SaveFailed` | `(s reason)` | A save failed. |
| Signal | `SourceChangeFailed` | `(s reason)` | `ChangeSource` could not show the picker. |

Capture starts when the daemon launches (ADR 0006). `Start` and `Stop`
pause and resume it (ADR 0014):

- `Start` returns as soon as the start is under way: `State` is `starting`
  when the call returns, and becomes `recording` or `error` later (the
  portal may keep its dialog open for minutes). Every start reads
  `config.toml` again and opens a new screen cast with the stored restore
  token, so no picker shows while the permission stands. It is also the
  retry after `error`.
- `Stop` returns with `State` `idle` and an empty buffer. The capture ends in
  the background. A `Stop` while a start waits for the portal wins.
- Neither fails: `Start` while starting or recording and `Stop` while idle
  do nothing.
- The global shortcut stays bound while stopped; a press then fails with
  `NotRecording`, like `Save`.

### Start by activation

An installed furikaerukoto has a D-Bus activation file, so a message to the
name starts the daemon if none runs, and with it a recording; that may show
the screen picker. Only `Save` and `Start` should do that (ADRs 0006 and
0014). Send everything else, reads included, with the flag `NO_AUTO_START`. A
`Save` that starts the daemon fails with `NotRecording`, because the buffer is
still empty.

Without a daemon, a call with `NO_AUTO_START` fails with
`org.freedesktop.DBus.Error.ServiceUnknown` or `NameHasNoOwner`.

Activation needs a Wayland session that systemd knows of
([details](architecture.md#start)). Without one the call fails with an error
of the bus.

The daemon exits when the app quits ([details](architecture.md#exit)). Clients
see that as `NameOwnerChanged`.

### Properties

Every property emits `org.freedesktop.DBus.Properties.PropertiesChanged`
when its value changes, so clients never need to poll. The daemon compares the
recorder's state once a second, and right after a save, `Start`, `Stop` and a
change of the screen. It sends a signal only for values that changed.

### `WakePhrase`

Whether the daemon listens to the microphone for the wake phrase (ADR 0024).
A detected phrase saves like the hotkey, with the same signals.

| Value | Meaning |
|---|---|
| `off` | Switched off (`[wake_phrase] enabled`), not recording, or the model is still loading. |
| `listening` | The microphone is being listened to. |
| `no_model` | The model for the chosen phrase is missing or damaged. The window downloads it; the daemon never does. |
| `no_microphone` | The recording has no microphone, or it failed. |
| `bluetooth` | The microphone was left out because it is a Bluetooth one (ADR 0021). |
| `failed` | Detection failed; the log says why. |

Once it is `no_model`, `no_microphone`, `bluetooth` or `failed`, the daemon does
not listen again until recording next starts: a model downloaded meanwhile is
not picked up. If the microphone fails while recording, the value becomes
`no_microphone`; if detection does, `failed`. Recording itself is never
affected. Clients must treat values they don't know as not listening.

### `WakePhraseModel`

ID and version of the model the daemon is listening with (ADR 0025), for
example `hey_clip_that-0.0.1` or `hey_jarvis-2.2.0`; empty unless `WakePhrase`
is `listening`. The version follows the last `-`. It can differ from
`[wake_phrase] model` in `config.toml` until recording next starts. Clients
must expect IDs they don't know.

### `Source`

What is recorded, as the portal describes it (ADR 0029). Empty unless `State`
is `recording`; clients must ignore keys they don't know. `type` is always
there while recording, the others only if the portal reports them.

| Key | Type | Meaning |
|---|---|---|
| `type` | `s` | `monitor`, the only value for now |
| `position` | `(ii)` | Top left corner in the desktop's layout |
| `size` | `(ii)` | Size in the desktop's layout |
| `mapping_id` | `s` | The portal's identifier; on KDE the output's name, such as `DP-1` |

The daemon doesn't know the screens, so clients find the name themselves: the
app takes the only screen with this position and size, or else the only one
called `mapping_id`, or else says "your screen".

The last `Source` signalled before a `ClipSaved` or `SaveFailed` belongs to
that save, also if the screen has changed since.

### `ChangeSource`

Shows the portal's screen picker, always, without the stored restore token.

- While it is open nothing changes: a running recording goes on and can be
  saved.
- Cancelling it changes nothing and is not reported.
- When a screen is picked, its token is stored, running saves finish, and the
  recording starts again on that screen with an empty buffer: `State` goes
  `starting`, then `recording` or `error`. From `idle` or `error` it starts
  one. A quick change may not show `starting`; `Source` and `BufferedSeconds`
  tell.
- `config.toml` is read before the picker shows. If it is invalid, or the
  portal fails, `SourceChangeFailed` says why and the recording goes on.
- A call while a start is under way or a picker is open does nothing.
- `Stop` wins: a screen picked afterwards is discarded, unless
  `ChangeSource` was called again in the meantime.

### `Save`

On success, `Save` returns the clip's path and emits `ClipSaved(path)`.
On failure, it returns one of the errors below **and** emits
`SaveFailed(reason)`. The signal lets the UI report failed saves that the CLI
or the hotkey started.

It answers when the file is in place. Saves run one at a time, so allow for a
long answer; the app waits 60 s.

Paths are sent as strings; a path that is not valid UTF-8 is converted lossily.
Clip names come from the daemon, so only the folder's name can cause this.

### `SaveLast`

Like `Save`, with the same signals and errors, for the last `seconds`. The
clip starts at the last keyframe at or before that moment (ADR 0002), so it
is up to one keyframe interval (1 s) longer. If less is buffered, or
`seconds` exceeds the configured length, it saves what `Save` would. 0 fails
with `SaveFailed`.

### `LiveBuffer`

For the window's "now" tab. Answered on request only: levels are never
signalled. The dictionary is empty unless `State` is `recording`; clients
must ignore keys they don't know.

| Key | Type | Meaning |
|---|---|---|
| `window_seconds` | `u` | Configured length of the buffer, as this recording uses it. |
| `codec` | `s` | `hevc` or `h264`. |
| `width`, `height` | `u` | Encoded size; missing until the encoder has reported it. |
| `framerate` | `u` | Frames per second. |
| `directory` | `s` | Where clips go. |
| `levels` | `a{say}` | Loudness by source: `system`, `microphone`, also when they are mixed into one track. A source that is off or delivers nothing is missing. |
| `level_milliseconds` | `u` | Time one level covers (100). |
| `level_start` | `t` | Number of the first level, counted from the start of the capture. |

All tracks start at `level_start` and have the same length; the last level
is the current moment. A level is the peak in decibels: 0 is −60 dBFS or
less, 255 is full scale. The levels cover what is buffered, at most the
configured length.

### Errors

| Error name | When |
|---|---|
| `fyi.yoroi.Furikaerukoto1.Error.NotRecording` | `Save` or `SaveLast` while the recorder is not recording. Message: `recording is not running`. |
| `fyi.yoroi.Furikaerukoto1.Error.SaveFailed` | The save failed, or `SaveLast` was called with 0 (also while not recording). The message is the reason. |

## States

| From | Event | To | `LastError` |
|---|---|---|---|
| `idle`, `error` | start requested | `starting` | cleared |
| `starting` | capture started | `recording` | empty |
| `starting`, `recording` | failed | `error` | the reason (`unknown error` if none) |
| `starting`, `recording`, `error` | stopped | `idle` | cleared |
| any | screen picked after `ChangeSource` | `starting` | cleared |

Other events don't change the state. A start can fail because of the config, the
portal, a cancelled picker or the pipeline. The daemon doesn't retry on its own:
`Start` does, and `ChangeSource` once a screen is picked.

## Examples

The CLI is a client of this interface:

```bash
furikaerukoto save     # prints the clip path; exit 1 on failure
furikaerukoto status   # state, buffer length and memory use
furikaerukoto stop     # stop recording and free the buffer
furikaerukoto start    # start recording again (starts the daemon if needed)
```

Exit status: 0 on success, 1 if the daemon failed or is not running, 2 for a
usage error. `status` reads all properties with one `GetAll`, so they come
from one snapshot. `stop` succeeds when no daemon runs: nothing is recording
then. `status` and `stop` never start the daemon.

Or with `busctl`, where `--auto-start=no` sets `NO_AUTO_START`:

```bash
busctl --user --auto-start=no introspect fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto
busctl --user --auto-start=no get-property fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto fyi.yoroi.Furikaerukoto1 State
busctl --user call fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto fyi.yoroi.Furikaerukoto1 Save
busctl --user monitor fyi.yoroi.Furikaerukoto
```
