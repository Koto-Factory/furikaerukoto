# D-Bus interface

The daemon (`furikaerukoto-daemon`) is the only process that captures. The CLI
and the UI control it over the session bus through this interface
(ADR 0001, amended by ADRs 0005, 0006, 0009 and 0014).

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
- `Stop` returns with `State` `idle` and an empty buffer. The screen
  sharing indicator goes off and the buffer's memory is freed in the
  background, once a save that still holds the buffer has finished. After
  the teardown the daemon calls glibc's `malloc_trim(0)`, so the freed pages
  go back to the system; without it, a stopped daemon kept almost all of its
  recording memory (#82). A
  `Stop` while a start waits for the portal wins: the capture that comes up
  afterwards is torn down.
- Neither fails: `Start` while starting or recording and `Stop` while idle
  do nothing.
- The global shortcut stays bound while stopped; a press then fails with
  `NotRecording`, like `Save`.

### Exit with the app

Once the app (ADR 0014) has owned `fyi.yoroi.Furikaerukoto.App`, the daemon
follows that name with `NameOwnerChanged`. When it loses its owner (Quit or
a crash of the app), the daemon stops capture and closes the screen cast. It
lets running saves finish and report their result, at most 60 s, and exits
with status 0, so systemd does not restart it. If the app is back by then, the
daemon stays and goes on following it; if it is back at once, recording just
goes on (ADR 0032). A daemon that never saw the
app (CLI only, `systemctl`) keeps running.

### Properties

Every property emits `org.freedesktop.DBus.Properties.PropertiesChanged`
when its value changes, so clients never need to poll. The daemon compares the
recorder's state once a second and after every `Save`, and sends a signal only
for values that changed. `BufferedSeconds` therefore changes at most once a
second.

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

Anything but `listening` stays until recording next starts. Recording itself is
never affected. Clients must treat values they don't know as not listening.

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
app takes the only screen with this position and size, or else the one called
`mapping_id`, or else says "your screen".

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
  one.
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

Paths are sent as strings; a path that is not valid UTF-8 is converted lossily.
Clip names come from the daemon (#15), so this should not happen.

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
| `fyi.yoroi.Furikaerukoto1.Error.NotRecording` | `Save` while the recorder is not recording. Message: `recording is not running`. |
| `fyi.yoroi.Furikaerukoto1.Error.SaveFailed` | The recorder tried to save and failed. The message is the reason. |

## States

| From | Event | To | `LastError` |
|---|---|---|---|
| `idle`, `error` | start requested | `starting` | cleared |
| `starting` | capture started | `recording` | empty |
| `starting`, `recording` | failed | `error` | the reason (`unknown error` if none) |
| `starting`, `recording`, `error` | stopped | `idle` | cleared |

Other events don't change the state. The model lives in
`crates/core/src/status.rs`.

## Single instance

Owning the name is the single-instance guarantee. The daemon requests it
without queueing and without allowing replacement. If another process owns it,
the daemon prints

```text
furikaerukoto-daemon: another instance already owns fyi.yoroi.Furikaerukoto on the session bus
```

to stderr and exits with status 1. Any other bus error (for example, no session
bus) also exits with status 1 and a message.

## Recorder

The service talks to the recorder through `furikaerukoto_core::recorder::Recorder`
(a status snapshot, `save`, `save_last`, `live_buffer`, `start`, `stop` and `change_source`). The daemon serves `CaptureRecorder`
(`crates/daemon/src/recorder.rs`, #48):

- At launch, after it owns the bus name, and on every `Start`, it reads
  `config.toml`, resolves the clip directory, registers the app ID and opens
  the ScreenCast portal (ADR 0005), then starts the capture pipeline
  (ADR 0006). `State` goes `idle` → `starting` → `recording`.
- Any failure (invalid config, `Registry.Register`, the user cancelling the
  picker, the pipeline) gives `error` with the reason in `LastError`,
  followed by `; start recording again to retry`. The daemon does not retry
  on its own: `Start` does (ADR 0014). A pipeline that fails or ends later
  does the same; its buffer is dropped.
- `Save` takes the clip at the moment of the call (ADR 0002 selection, packet
  references cloned under the lock), then remuxes it on its own thread into
  a hidden `.saving-*.mp4` in the clip directory and moves it to its final
  name (#15). Saves run one at a time. Each save logs its path, size and
  duration to stderr (the journal under systemd).

`IdleRecorder` (always `idle`, `Save` fails with `NotRecording`) remains for
tests.

## Installing

The Arch package (`packaging/arch/PKGBUILD`, ADR 0010) installs the binaries
to `/usr/bin`, plus the `.desktop` file, the systemd user unit
`app-fyi.yoroi.Furikaerukoto.service` and the D-Bus activation file, all
with absolute paths. The unit has no `[Install]` section: it is not enabled
at login, the app starts it (ADR 0014).

```bash
(cd packaging/arch && makepkg -si)
journalctl --user -u app-fyi.yoroi.Furikaerukoto.service -f
```

The unit is `Type=dbus` on the bus name, `Restart=on-failure` (crashes
only: a capture failure keeps the daemon running in `error`), with at most
3 starts in 120 s so a crash loop cannot keep showing the screen picker.
`furikaerukoto save` with no daemon running activates the unit through
`SystemdService=`.

Activation needs `WAYLAND_DISPLAY` in the systemd user manager's
environment (`ConditionEnvironment=`, ADR 0016); without it the unit is
skipped, for example from SSH or a TTY. It does not need
`graphical-session.target`, which some desktops (Cutefish) never start.

## Global shortcut

Once capture runs, the daemon binds one shortcut through the
GlobalShortcuts portal (#11): id `save-clip`, suggested key
**Ctrl+Shift+F9**. KDE asks once to confirm it and lists it under System
Settings → Shortcuts → furikaerukoto, where the key can be changed. A press
saves exactly like `Save`, including the `ClipSaved` / `SaveFailed`
signals; the result is logged. Presses within 0.5 s count as one.
If the confirmation dialog is cancelled, or the portal later closes the
shortcut session, the daemon logs it and keeps recording; the next
successful start (`Stop`, then `Start`) or a restart binds the shortcut
again. Stopping recording keeps a bound shortcut.

Without the portal (other desktops, older portals) the daemon logs

```text
furikaerukoto-daemon: global shortcut portal unavailable (…); bind `furikaerukoto save` to a key in your desktop's shortcut settings instead
```

and keeps running. The fallback is a custom shortcut in the compositor
that runs `furikaerukoto save` (KDE: System Settings → Shortcuts → Add New
→ Command; Hyprland: `bind = CTRL SHIFT, F9, exec, furikaerukoto save`;
Sway: `bindsym Ctrl+Shift+F9 exec furikaerukoto save`).
## Audio tracks

Two sources are recorded: system audio (the default output's monitor) and
the microphone (the default input). `[audio] system` / `microphone` in
`config.toml` switch them off. `[audio] tracks` says how a clip stores them
(ADR 0020); the track titles say what is in it (ADR 0007):

| `tracks` | Audio tracks after the video |
|---|---|
| `"mixed"` (default) | One AAC track with both sources, titled **Mixed** |
| `"separate"` | **System**, then **Microphone**, an AAC track each |

With only one source on or available at the start, both give the same: one
track titled **System** or **Microphone**. A track that is silent because
its source delivered nothing for the whole clip is left out.

The mix adds both sources at unchanged volume before the encoder, so a mixed
clip can't be split later. A source that stalls, fails or ends is silence in
the mix and the other one goes on; when the last one is gone, the track ends.
There is no limiter: if both together exceed full scale, the peaks clip.
With FFmpeg 7 (Debian 13) the AAC encoder turns the whole mix down in those
moments instead.

Neither source is pinned to a device, and both set
`node.dont-reconnect=false` (`pipewiresrc` otherwise connects with
`DONT_RECONNECT`), so when the default output or input changes (a headset
is plugged in, or unplugged), WirePlumber moves the stream to the new
default. The gap during the switch is filled with silence (`audiorate`),
so the audio after it stays in sync; drift between timestamps and samples
is corrected at 10 ms, under one AAC frame (ADR 0002).

While a device is gone and nothing replaces it, the stream waits for a
reconnect.

Audio never stops the video (ADR 0021). Each start lists the devices there
are and leaves out a track without one. An audio source that fails, at the
start or later, ends only its own track or its part of the mix. Both are logged with the reason and
are not on D-Bus yet; `Stop`, then `Start` tries again.

A Bluetooth headset as default input is not recorded: using its microphone
switches it to its low-quality headset profile.
`[audio] bluetooth_microphone = true` records it anyway.

Known limits:

- A device plugged in after the start is not recorded if its track was left
  out or failed. That includes a start at login before the devices are up.
- If the default input becomes a Bluetooth one while recording, the stream
  follows it and the headset switches profile.
- With a virtual input as default (noise suppression, for example) and a
  Bluetooth headset connected, the microphone is left out, because the
  default can't be told.
- The first fraction of a second of a recording has no audio.

A stream moved by hand (pavucontrol, Plasma) is remembered
by WirePlumber and stays on that device instead of following the default.

## Notifications

The daemon shows a desktop notification (`org.freedesktop.Notifications`,
#19) when a clip is saved (from the hotkey, the CLI or the UI), when a save
fails, and when capture stops (`State` → `error`). Capture stopping is critical,
so it stays until dismissed; save results are normal. `[notifications] enabled = false` in
`config.toml` turns them off. Without a notification server the daemon
logs the failure and carries on; notifications never delay a save.

While the save popup is up (below), it reports saves instead: the daemon
skips the saved and failed notifications, never the capture-stopped one.

## The app

`furikaerukoto-ui` without arguments is the app (ADRs 0014, 0015, #83). It
lives in the tray and shows the window; `--background` (for autostart)
shows only the tray icon. At start it calls `Start` with D-Bus activation,
which launches the daemon in `app-fyi.yoroi.Furikaerukoto.service`. Its
bus name is what the daemon follows to stop with it (above), so quitting
the app, or the app crashing, stops recording and the daemon.

If activation fails (the unit was skipped or its start job failed), the
app runs the `furikaerukoto-daemon` next to its own executable itself and
waits up to 10 s for it to own its name (ADR 0016). That daemon has no
`Restart=` and doesn't show in `systemctl --user`, and its log goes to the
app's. The tray menu and tooltip say `Running without systemd: <reason>`
while it runs. If that start fails too, the status line says
`Cannot start: <reason>`. Resume tries activation first again. The CLI
never starts the daemon itself.

The tray icon: a left click opens or closes the window; the menu shows the
status (`Recording · 58 s`, `Paused`, an error), Pause / Resume recording
(`Stop` / `Start`), Save clip, Open furikaerukoto and Quit. Quit is also in
the window (Ctrl+Q, and on the settings page). Closing the window returns
to the tray. While there is no tray (`org.kde.StatusNotifierWatcher` has no
owner), closing the window quits the app. The app waits for the name, and
once a tray was there, closing the window returns to it (ADR 0018).

"Start with the desktop" on the settings page writes or removes
`$XDG_CONFIG_HOME/autostart/fyi.yoroi.Furikaerukoto.desktop`
(`Exec="…/furikaerukoto-ui" --background`, #84). The file is the setting:
the page follows changes to it, and an entry with `Hidden=true` or
`X-GNOME-Autostart-enabled=false` is off. `--background` never opens the
window at start, even without a tray (ADR 0018).

The window is a child process, `furikaerukoto-ui --window`: closing it
returns all its memory, which a window destroyed inside a running Qt
process does not (spike #81). It ends with the app (`PR_SET_PDEATHSIG`).
`--window` started by hand, `--demo` and `--screenshot` run the window
alone, without the app.

The "now" tab is shown first (`--tab now|clips|settings` picks another). It
follows the properties, and calls `LiveBuffer` twice a second only while it
is on screen and the state is `recording`. Its buttons call `SaveLast(30)`,
`Save`, `ChangeSource` and, while paused or after an error, `Start`.

Private interfaces (not API, may change):

| Bus name | Object | Interface | Methods |
|---|---|---|---|
| `fyi.yoroi.Furikaerukoto.App` | `/fyi/yoroi/Furikaerukoto/App` | `fyi.yoroi.Furikaerukoto.App1` | `Activate()`: show or raise the window; `Quit()` |
| `fyi.yoroi.Furikaerukoto.Window` | `/fyi/yoroi/Furikaerukoto/Window` | `fyi.yoroi.Furikaerukoto.Window1` | `Raise()` |

A second launch finds `…App` taken, calls `Activate()` on the running app
and exits with status 0. With `--background` it exits without the call.

## Save popup

The app shows the save popup (ADR 0013, #70) as a layer-shell overlay at
the top right of the active monitor for every `ClipSaved` and `SaveFailed`,
whatever started the save. It reads the clip's length and size from the
file and takes the screen from `Source`. The overlay exists only while a popup shows. (Until #83 this was a
separate process, `furikaerukoto-ui --popup` in `furikaerukoto-popup.service`;
both are gone.)

| | |
|---|---|
| Bus name | `fyi.yoroi.Furikaerukoto.Popup` (a marker: no object, no interface) |
| Owned | while `[popup] enabled` is on, the overlay can show and the app follows the daemon |

The daemon follows that name's `NameOwnerChanged` and skips save
notifications while it has an owner. So each save is reported once: by the
popup where layer-shell works (KDE, Hyprland, Sway), by a notification
elsewhere, with the popup off, or when the app is not running (`furikaerukoto
save` from a shortcut without the app).

Everything is event-driven, nothing polls: saves arrive as signals, the
daemon's presence as `NameOwnerChanged`, and changes to `config.toml` as
file-system events (inotify on the config folder and file).
`[popup] enabled = false` applies at once: the app releases the name.

At start the app asks the compositor once whether it offers
`zwlr_layer_shell_v1` (a Wayland registry roundtrip). Without it (GNOME, an
X11 session), or without `layer-shell-qt`, it logs why and shows no popup:
layer-shell-qt would otherwise open the overlay as an ordinary window. The
daemon then keeps notifying. The same goes if the app cannot follow the
daemon's signals: it logs why, gives the name up and keeps running.

## Trying it

The daemon needs `fyi.yoroi.Furikaerukoto.desktop` installed, or
`Registry.Register` fails and it stays in `error` (ADR 0005). Its `Exec`
must name a program that exists (absolute path), or the portal rejects the
app ID. The template's `Exec` is the window (`furikaerukoto-ui`), which
`cargo build --release` builds too. The dev entry below shows up in the menu and opens the dev
build's window; if you build without the UI, point `Exec` at
`furikaerukoto-daemon` and add `NoDisplay=true`, or `Register` fails with
"App info not found". The dev entry in `~/.local/share/applications`
overrides the package's; delete it when you go back to the package. For a
development build:

```bash
cargo build --release
sed "s#@bindir@#$PWD/target/release#" data/fyi.yoroi.Furikaerukoto.desktop.in \
    > ~/.local/share/applications/fyi.yoroi.Furikaerukoto.desktop
target/release/furikaerukoto-daemon
```

The first start shows the screen picker. The portal's restore token is then
kept in `$XDG_STATE_HOME/furikaerukoto/screencast-token` (`~/.local/state/…`,
mode 0600) and offered on every later start, so the picker stays away until
the permission is revoked (#14). `ChangeSource` asks again. A token
that can't be read or written is logged; capture still runs.


With the daemon running, the CLI (#12) covers `Save` and the properties:

```bash
furikaerukoto save     # prints the clip path; exit 1 on failure
furikaerukoto status   # state, buffer length and memory use
furikaerukoto stop     # stop recording and free the buffer
furikaerukoto start    # start recording again (starts the daemon if needed)
```

Exit status: 0 on success, 1 if the daemon failed or is not running, 2 for a
usage error. `status` reads all properties with one `GetAll`, so they come
from one snapshot. `status` sends it with `NO_AUTO_START`, so it never starts
the daemon (starting it starts recording, ADR 0006). `save` allows D-Bus
activation, so once the activation file is installed (#18), `save` starts a
missing daemon; that first save fails with `NotRecording` because the buffer
is still empty. `start` allows activation too (a new daemon starts recording
on its own). `stop` sends `NO_AUTO_START` and succeeds when no daemon runs:
nothing is recording then.

Or with `busctl` (`--auto-start=no` on reads, or they start the daemon once the activation file is installed; only `Save` and `Start` should, ADR 0006 and 0014):

```bash
busctl --user --auto-start=no introspect fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto
busctl --user --auto-start=no get-property fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto fyi.yoroi.Furikaerukoto1 State
busctl --user call fyi.yoroi.Furikaerukoto /fyi/yoroi/Furikaerukoto fyi.yoroi.Furikaerukoto1 Save
busctl --user monitor fyi.yoroi.Furikaerukoto
```

## Tests

The daemon's tests (`crates/daemon/tests/`) start their own `dbus-daemon` with
a config that has no service directories, and give every child process an
explicit `DBUS_SESSION_BUS_ADDRESS`. They never touch the user's session bus.
Without `dbus-daemon`, the interface tests fall back to a peer-to-peer
connection; the binary tests need it (package `dbus`).
