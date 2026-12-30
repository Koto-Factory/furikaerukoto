# Architecture

How furikaerukoto works today, for someone new to the code. The reasons are in the
[ADRs](adr/), the D-Bus API is in [dbus.md](dbus.md), and settings and everyday use are in
the [user guide](guide.md).

## Processes

| Process | Started by | Ends | Job |
|---|---|---|---|
| `furikaerukoto-daemon` | D-Bus activation through systemd, or the app | with the app, see [Lifetimes](#lifetimes) | Captures, holds the buffer, writes clips, serves the D-Bus API. The only process that captures. |
| `furikaerukoto-ui` (the app) | the user or autostart | on Quit | Tray icon and save popup; starts the daemon and the window |
| `furikaerukoto-ui --window` | the app | when closed, or with the app | The window: "now" tab, clip library, settings |
| `furikaerukoto` (the CLI) | the user or a script | after one call | Sends one request to the daemon |

They talk over the session bus only (ADRs 0001, 0014 and 0015); there are no sockets of our
own.

```mermaid
flowchart LR
    cli["furikaerukoto<br>(CLI)"] -- "Furikaerukoto1" --> daemon["furikaerukoto-daemon"]
    app["furikaerukoto-ui<br>(tray, popup)"] -- "Furikaerukoto1" --> daemon
    window["furikaerukoto-ui --window"] -- "Furikaerukoto1" --> daemon
    app -- "starts, Raise()" --> window
    window -- "Resume(), Restart(), Quit()" --> app
    daemon -- "ScreenCast, GlobalShortcuts" --> portal["xdg-desktop-portal"]
    daemon -- "video, audio" --> pipewire["PipeWire"]
```

## Bus names

| Bus name | Owner | Object and interface | For |
|---|---|---|---|
| `fyi.yoroi.Furikaerukoto` | daemon | see [dbus.md](dbus.md) | The public API |
| `fyi.yoroi.Furikaerukoto.App` | app | `/fyi/yoroi/Furikaerukoto/App`, `fyi.yoroi.Furikaerukoto.App1`: `Activate()` shows or raises the window, `Resume()`, `Restart()`, `Quit()` | One app at a time; the daemon follows the name to end with the app |
| `fyi.yoroi.Furikaerukoto.Window` | window | `/fyi/yoroi/Furikaerukoto/Window`, `fyi.yoroi.Furikaerukoto.Window1`: `Raise()` | Lets the app bring the window to the front |
| `fyi.yoroi.Furikaerukoto.Popup` | app | none, the name is a marker | Tells the daemon that the popup reports saves |

All but the first are private: they are not API and may change (ADRs 0013, 0014 and 0015).

Names are taken without queueing and without allowing replacement, so the daemon's and the
app's name are also their single-instance guarantee. A second daemon prints

```text
furikaerukoto-daemon: another instance already owns fyi.yoroi.Furikaerukoto on the session bus
```

to stderr and exits with status 1. So does a daemon that cannot use the bus, at the start
or later, with the bus error as the message. A second app calls `Activate()` on the running
one and exits with status 0; with `--background` it exits without the call.

## Lifetimes

### Start

The app takes its name, shows the tray icon and calls `Start` with D-Bus activation. That
starts the daemon in the systemd user unit `app-fyi.yoroi.Furikaerukoto.service`. The
daemon takes its name first and then starts recording by itself (ADR 0006).
`furikaerukoto save` and `furikaerukoto start` activate it too.

The unit is `Type=dbus` and is not enabled at login: it has no `[Install]` section. It has
`Restart=on-failure`, with at most 3 starts in 120 s so a crash loop cannot keep showing
the screen picker. A failed capture is no crash: the daemon stays in `error`. The unit
needs `WAYLAND_DISPLAY` in the systemd user manager's environment
(`ConditionEnvironment=`); without it, for example from SSH or a TTY, it is skipped. It
does not need `graphical-session.target`, which some desktops never start, but stops with
it where there is one (ADR 0016).

If activation fails, the app runs the `furikaerukoto-daemon` next to its own executable
and waits up to 10 s for it to own its name (ADR 0016). That daemon is not restarted after
a crash, does not show in `systemctl --user`, and logs to the app's stderr. While it runs,
the tray menu and tooltip say `Running without systemd: <reason>`. If this start fails too,
the status line says `Cannot start: <reason>`. "Resume recording" goes the same way,
activation first. The CLI never runs the daemon itself.

The window sends `Resume` or `Restart` to the running app with activation
disabled (ADR 0034). Only Restart asks the app to Stop first. Both wait
for the result of the same start as the tray, up to 40 s for Resume and
45 s for Restart (5 s Stop, 25 s Start, 10 s fallback, 5 s dispatch).
The picker can stay open longer. State and LastError report the eventual
capture result. A standalone window needs the app for these two actions.

### Exit

The daemon follows the name `…App` from its start. When the app was there and its name
loses the owner, by Quit or a crash, the daemon (ADRs 0014 and 0032):

1. stops capture and closes the screen cast;
2. waits for running saves, at most 60 s in all, including their answer, signal and
   notification;
3. exits with status 0, so systemd does not restart it.

If the app is back before step 1, recording goes on. If it is back before step 3, the
daemon stays, stopped, and goes on following the name; the app's `Start` makes it record
again. A daemon that never saw the app (CLI only, `systemctl`) keeps running.

The window ends with the app, also if the app crashes (`PR_SET_PDEATHSIG`). On Quit the app
ends the window and waits for it.

## Recorder

The D-Bus service talks to the recorder through the trait
`furikaerukoto_core::recorder::Recorder`. The daemon serves `CaptureRecorder`
(`crates/daemon/src/recorder.rs`); `IdleRecorder`, always `idle`, is for tests. The state
model is in `crates/core/src/status.rs` and `lifecycle.rs`.

**Start.** Every start, at launch or by `Start`, reads `config.toml`, finds the clip folder
and deletes temporary files there that a dead daemon left behind. It opens a ScreenCast
session with the stored restore token, lists the audio devices and starts the pipeline.
The app ID is registered with the portal once per process, before its first session
(ADR 0005). `State` goes `idle` → `starting` → `recording`.

**Capture.** GStreamer takes the screen from PipeWire, encodes it on the GPU through VA-API
(DMA-BUF where the driver allows it, shared memory otherwise, ADR 0017) or, if set, on the
CPU (ADR 0023). The encoded packets go into the replay buffer in memory. It drops whole
groups of pictures that are older than the configured length or exceed the memory limit,
but keeps at least two keyframes (ADRs 0002 and 0004). No video or audio is written to disk
until a save.

**Failure.** An invalid config, a failed registration, a cancelled picker or a failed
pipeline gives `error`, with the reason in `LastError` followed by
`; start recording again to retry`. A capture that fails or ends later, or delivers no
video for 10 s (15 s for the first frame), does the same and loses its buffer. The daemon
never retries on its own.

**Save.** A save takes its packets at the moment of the call: references, no copies. A
thread of its own writes them to a hidden temporary file in the clip folder and then gives
it the final name; an existing file is never overwritten. Saves run one at a time. Each one
logs the clip's path and size and how long the save took. Clips are MP4 (ADR 0003).

**Stop.** The pipeline and the screen cast end in the background, and the desktop's sharing
indicator goes off. At the end the daemon calls glibc's `malloc_trim(0)`, or most of the
buffer's memory would stay with the process. What a running save still holds is freed when
it finishes, and goes back to the system with the next teardown. If a start is waiting for
the portal, the capture that comes up afterwards is torn down.

**Change of the screen.** `ChangeSource` opens the picker without the restore token while
the recording goes on. When a screen is picked, the daemon stores its token, waits for
running saves, and starts again with an empty buffer (ADR 0029).

## Global shortcut

After the first successful start the daemon binds one shortcut through the GlobalShortcuts
portal: id `save-clip`, suggested key **Ctrl+Shift+F9**. A press saves exactly like the
D-Bus call `Save`, with the same signals; the result is logged. Presses within 0.5 s count
as one. The shortcut stays bound while recording is stopped; a press then fails like
`Save`. KDE asks once to confirm the key and lists it under System Settings → Shortcuts →
furikaerukoto.

If the dialog is cancelled, or the portal closes the shortcut session later, the daemon
logs it and keeps recording. The next successful start binds the shortcut again.

Without the portal the daemon logs

```text
furikaerukoto-daemon: global shortcut portal unavailable (…); bind `furikaerukoto save` to a key in your desktop's shortcut settings instead
```

and keeps running. The way out is a shortcut of the desktop that runs `furikaerukoto save`:

- KDE: System Settings → Shortcuts → Add New → Command
- Hyprland: `bind = CTRL SHIFT, F9, exec, furikaerukoto save`
- Sway: `bindsym Ctrl+Shift+F9 exec furikaerukoto save`

## Audio

Two sources are recorded: system audio (the default output's monitor) and the microphone
(the default input). `[audio] system` and `microphone` in `config.toml` switch them off.
`[audio] tracks` says how a clip stores them (ADR 0020); the track titles say what is in
them (ADR 0007):

| `tracks` | Audio tracks after the video |
|---|---|
| `"mixed"` (default) | One AAC track with both sources, titled **Mixed** |
| `"separate"` | **System**, then **Microphone**, an AAC track each |

With only one source on or available at the start, both give the same: one track titled
**System** or **Microphone**. A track whose source delivered nothing for the whole clip is
left out.

**Mixing.** Both sources are added at unchanged volume before the encoder, so a mixed clip
can't be split later. A source that stalls, fails or ends is silence in the mix and the
other one goes on; when the last one is gone, the track ends. There is no limiter: if both
together exceed full scale, the peaks clip. With FFmpeg 7 (Debian 13) the AAC encoder turns
the whole mix down in those moments instead.

**Default devices.** Neither source is pinned to a device, and both set
`node.dont-reconnect=false`, which `pipewiresrc` does not do by itself. So when the default
output or input changes, WirePlumber moves the stream to the new one. A stream moved by
hand (pavucontrol, Plasma) is remembered by WirePlumber and stays on that device. While a
device is gone and nothing replaces it, the stream waits for a reconnect. Gaps are filled
with silence (`audiorate`), so the audio after them stays in sync; drift between timestamps
and samples is corrected at 10 ms, under one AAC frame (ADR 0002).

**Missing devices.** Audio never stops the video (ADR 0021). Each start lists the devices
and leaves out a source without one. A source that fails, at the start or later, ends only
its own track or its part of the mix. Both are logged with the reason and are not on D-Bus;
stopping and starting tries again.

**Bluetooth.** A Bluetooth headset as default input is not recorded, because using its
microphone switches it to its low-quality profile. `[audio] bluetooth_microphone = true`
records it anyway.

Known limits:

- A device plugged in after the start is not recorded if its source was left out or failed.
  That includes a start at login before the devices are up.
- If the default input becomes a Bluetooth one while recording, the stream follows it and
  the headset switches profile.
- With a virtual input as default (noise suppression, for example) and a Bluetooth headset
  connected, the microphone is left out, because the default can't be told.
- The first fraction of a second of a recording has no audio.

## Wake phrase

If `[wake_phrase] enabled` is on, the daemon listens for the phrase while it records
(ADRs 0024 and 0025). Detection runs in a thread of the daemon, on the microphone audio of
the recording before it is mixed or encoded; it never opens the microphone by itself. If it
falls behind, it skips audio and the recording is not affected. A detected phrase saves like
the hotkey. After one, detection pauses for 2 s.

The model is loaded at each start of the recording, after a check of its SHA-256. The
daemon only reads models. The window downloads them from GitHub when the user clicks. It
also asks GitHub for newer versions: on a click, and once per window when the settings page
is shown and one of our own models is installed. Nothing else uses the network.

## Notifications

The daemon shows a desktop notification (`org.freedesktop.Notifications`) when a clip is
saved, when a save fails, and when `State` becomes `error`. The last one is critical, so it
stays until dismissed. `[notifications] enabled = false` turns them off; the daemon
reads it at each start of the recording and before the screen picker. If the config is
invalid then, they are on. Without a notification server the daemon logs the failure and
carries on. Notifications never delay a save, but the exit waits for those about saves, at
most 3 s each and within the 60 s.

While `…Popup` has an owner, the daemon skips the notifications about saves, never the one
about `error`. So each save is reported once: by the popup where it can show, by a
notification elsewhere, with the popup off, or without the app.

## App

`furikaerukoto-ui` without arguments is the app: it shows the tray icon and opens the
window. With `--background`, for autostart, it never opens the window at start, even
without a tray (ADR 0018).

A left click on the tray icon opens or closes the window. The menu has the status
(`Recording · 58 s`, `Paused`, an error), Pause / Resume recording (`Stop` / `Start`), Save
clip, Open furikaerukoto and Quit. Quit is also in the window: Ctrl+Q, and on the settings
page.

Closing the window returns to the tray. While there is no tray
(`org.kde.StatusNotifierWatcher` has no owner), it quits the app. The app waits for that
name, and once a tray was there, closing the window always returns to it (ADR 0018).

## Window

The window is a process of its own because closing it then returns all its memory
(ADR 0015). `--window`, `--demo` and `--screenshot` run it by hand, without the app;
`--tab now|clips|settings` with one of them picks the first tab.

- **"now"** follows the daemon's properties. It calls `LiveBuffer` twice a second, only
  while it is on screen and the state is `recording` (ADR 0022). Its buttons call
  `SaveLast(30)`, `Save`, `ChangeSource` and, while paused, absent or in error, the app’s `Resume`.
- **The clip library** reads the clip folder itself and watches it (ADR 0009). It renames
  clips, moves them to the trash and deletes them (ADR 0030); the daemon has no part in it.
- **Settings** edits `config.toml` one key at a time and keeps comments (ADR 0019). The
  daemon does not follow the file: recording uses a change from its next start. The app and
  the window follow it, so `[popup]` and `[appearance]` apply at once.
- **"Start with the desktop"** writes or removes the autostart entry, which runs
  `furikaerukoto-ui --background`. The file is the setting: the page follows it, and an
  entry with `Hidden=true` or `X-GNOME-Autostart-enabled=false` is off.

## Save popup

The app shows the popup (ADRs 0013 and 0014) as a layer-shell overlay at the top right of
the active monitor for every `ClipSaved` and `SaveFailed`, whatever started the save. It
reads the clip's length and size from the file and takes the screen from `Source`. The
overlay exists only while a popup shows.

The app owns `…Popup` while `[popup] enabled` is on, the overlay can show, and the app
follows the daemon's signals. Nothing polls: saves arrive as signals, the daemon's presence
as `NameOwnerChanged`, and changes to `config.toml` through inotify.

At start the app asks the compositor once whether it offers `zwlr_layer_shell_v1`. Without
it (GNOME, an X11 session), or without `layer-shell-qt`, it logs why and shows no popup:
layer-shell-qt would otherwise open the overlay as an ordinary window. If the app cannot
follow the daemon, it logs why, gives the name up and keeps running. In both cases the
daemon notifies instead.

## Files

The variables default to `~/.config`, `~/.local/share`, `~/.local/state` and `~/.cache`.
"Window" and "app" are the two processes of `furikaerukoto-ui`. Caches that libraries keep in
folders of their own, such as GStreamer's, are not listed.

| File | Written by | Read by |
|---|---|---|
| `$XDG_CONFIG_HOME/furikaerukoto/config.toml` | user; window (settings page) | daemon, at each start of the recording and before the screen picker; app and window, which follow it |
| `$XDG_CONFIG_HOME/user-dirs.dirs` | desktop | daemon and window, for `XDG_VIDEOS_DIR` |
| `$XDG_CONFIG_HOME/autostart/fyi.yoroi.Furikaerukoto.desktop` | window | desktop; window |
| `$XDG_STATE_HOME/furikaerukoto/screencast-token`: the portal's restore token, mode 0600 | daemon | daemon |
| `$XDG_DATA_HOME/furikaerukoto/models/*.onnx`: wake phrase models | window (downloads, deletes) | daemon; window |
| `$XDG_DATA_HOME/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg`: the icon in the colours "mono" and "forest", removed for "indigo" (ADR 0028) | app | desktop |
| `$XDG_CACHE_HOME/furikaerukoto/thumbnails/*.jpg` | window (also deletes unused ones) | window |
| `$XDG_CACHE_HOME/furikaerukoto/`: `qmlcache`, `qtshadercache-*`, `qtpipelinecache-*` | Qt | Qt |
| Clips, `Clip_YYYY-MM-DD_HH-MM-SS.mp4` in `[clips] directory` or `$XDG_VIDEOS_DIR/Clips` | daemon; window renames, trashes and deletes | window; app, for the popup |
| `$XDG_DATA_HOME/Trash`, or the trash folder of the clips' disk | window | desktop |
| `.saving-<pid>-<n>.mp4` in the clip folder, and while it is being written `..saving-<pid>-<n>.mp4.<pid>-<m>.part`: a save in progress | daemon | daemon |

Config, token, models, icon, autostart entry and thumbnails are written to a temporary file
in the same folder first and then renamed, so no reader sees half a file.

The restore token is offered on every start, so the picker stays away until the permission
is revoked. A token that can't be read or written is logged; capture still runs. The
permission itself and the key of the shortcut are kept by the portal and the desktop.

Logs go to stderr: for a daemon under systemd that is the journal
(`journalctl --user -u app-fyi.yoroi.Furikaerukoto.service`).

## Installed files

The Arch package (`packaging/arch/PKGBUILD`, ADR 0010) and the Debian package
(`packaging/debian/build-deb.sh`) install the same files; the
[user guide](guide.md#installing-in-detail) says how to build them. The data files come
from `data/`, with absolute paths in place of `@bindir@`:

- `/usr/bin/furikaerukoto`, `furikaerukoto-daemon` and `furikaerukoto-ui`
- `/usr/share/applications/fyi.yoroi.Furikaerukoto.desktop`, which starts the app and is
  what the portal knows the daemon by (ADR 0005)
- `/usr/lib/systemd/user/app-fyi.yoroi.Furikaerukoto.service`
- `/usr/share/dbus-1/services/fyi.yoroi.Furikaerukoto.service`, the activation file; it
  names the unit in `SystemdService=`
- `/usr/share/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg`
- the licence of the bundled fonts

## Running a development build

The daemon needs `fyi.yoroi.Furikaerukoto.desktop` installed, or `Registry.Register` fails
and it stays in `error` (ADR 0005). `Exec` must name a program that exists, with an absolute
path, or the portal rejects the app ID with "App info not found".

```bash
cargo build --release
sed "s#@bindir@#$PWD/target/release#" data/fyi.yoroi.Furikaerukoto.desktop.in \
    > ~/.local/share/applications/fyi.yoroi.Furikaerukoto.desktop
target/release/furikaerukoto-daemon
```

This entry overrides the package's and starts the development build's app from the menu.
Delete it when you go back to the package. If you build without the UI, point `Exec` at
`furikaerukoto-daemon` and add `NoDisplay=true`. The first start shows the screen picker.

## Tests

The tests never touch the user's session bus. Those of the daemon, the CLI and the UI start
a `dbus-daemon` of their own (package `dbus`), and child processes get its address in
`DBUS_SESSION_BUS_ADDRESS`. Its service directories are the test's own or missing, so
nothing installed can be activated. Without `dbus-daemon`, most of the daemon's interface
tests (`crates/daemon/tests/service.rs`) use a peer-to-peer connection; the other tests
that need a bus fail.
