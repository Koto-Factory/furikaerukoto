# User guide

Everything the [README](../README.md) leaves out: packaging details, every way to save a
clip, all settings, and what to do when something fails.

## Requirements

- Wayland with xdg-desktop-portal (ScreenCast and, for the hotkey, GlobalShortcuts).
  KDE Plasma 6 is the main target.
- PipeWire with WirePlumber.
- A VA-API GPU that encodes HEVC or H.264. Without one, the CPU can do it at a cost: see
  [No video encoder in your GPU?](#no-video-encoder-in-your-gpu)
- GStreamer (developed and tested with 1.28) with `gst-plugins-base`, `-good`, `-bad`, `gst-libav`,
  `gst-plugin-va` and `gst-plugin-pipewire`. Only for encoding on the CPU:
  `gst-plugins-ugly`.
- For the window (optional): Qt 6 (base, declarative and multimedia); `layer-shell-qt` for the save
  popup (KDE, Hyprland, Sway; on GNOME there is no popup, only the notification).
- Rust 1.100 or newer to build (pinned in `rust-toolchain.toml`).

Package names for Arch are in [docs/dependencies.md](dependencies.md).

## Installing in detail

### Arch

Arch Linux and derivatives (CachyOS, EndeavourOS, …). From a clone of this repository:

```bash
cd packaging/arch
makepkg -si
```

This builds the committed state of your checkout (uncommitted changes are left out) and
installs the package `furikaerukoto-git`: the binaries in `/usr/bin`, the `.desktop`
file, the app icon, the systemd user unit and the D-Bus service ([ADR 0010](adr/0010-arch-package-install-layout.md)).
`makepkg -s` installs the build dependencies; with `rustup` instead of the `rust`
package, use `makepkg -si --nodeps` after installing the runtime dependencies
yourself. To update, pull and run `makepkg -si` again.

### Debian

There is no repository yet, only a script that builds a `.deb` from the committed state
of your checkout. On any system with Docker:

```bash
packaging/debian/build-deb.sh --docker debian:sid
```

On Debian itself, run it without `--docker`; it names the build dependencies that are
missing. The package lands in `target/debian/<codename>/`; install it with
`sudo apt install ./<file>.deb`. Build for the release you run: a package needs at least
the library versions it was built with, and one built on sid needs exactly that Qt
version, so rebuild it after a Qt update.

On Debian 13 (trixie), use `--docker debian:trixie`.

### First start

Start **furikaerukoto** from the application menu. It lives in the tray and records while
it runs. To start it at every login, turn on **Start with the desktop** on the window's
settings page: it then starts in the tray, without opening the window. The setting is the
file `~/.config/autostart/fyi.yoroi.Furikaerukoto.desktop`, so your desktop's own
autostart settings show it too.

**Enabled the daemon at login with an older version?** The app starts it now. Turn the
unit off, and use the setting instead:

```bash
systemctl --user disable app-fyi.yoroi.Furikaerukoto.service
```

The first start shows the screen picker. Your choice is remembered (the portal's
restore token), so later starts don't ask again.

**To record another screen,** press "change screen" on the "now" tab and pick it. The
buffer starts again from zero, so save first if you want to keep what it holds; that also
works while the picker is open. Cancelling the picker changes nothing.

**If something fails** (picker cancelled, invalid config, capture stopped), the daemon
goes to `error` and stays there: it never retries on its own (ADR 0006).
`furikaerukoto status` shows why. Fix the cause, then:

```bash
systemctl --user restart app-fyi.yoroi.Furikaerukoto.service
```

To uninstall, quit furikaerukoto from its tray menu, then remove the package (config,
state and clips are kept; the portal permission, the KDE shortcut entry and the
autostart entry stay too, which does nothing without the program):

```bash
sudo pacman -R furikaerukoto-git    # Debian: sudo apt remove furikaerukoto
```

With the mono or forest colours, the grey or green app icon stays behind in your
home folder. Switch back to "indigo" before you uninstall, or delete it afterwards:

```bash
rm ~/.local/share/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg
```

## Usage

- **Hotkey:** `Ctrl+Shift+F9` saves a clip. It is the suggested shortcut, bound once
  capture is recording; the desktop may ask you to confirm it or pick another. If you
  cancel that, pause and resume recording to be asked again. On KDE, change it in System
  Settings → Shortcuts → furikaerukoto. If your compositor has no GlobalShortcuts portal, bind
  `furikaerukoto save` to a key there.
- **By voice (off by default):** say "hey clip that", "video aufzeichnen" (German) or "hey
  jarvis" to save the whole replay, like the hotkey does. In the settings, under "wake
  phrase", download a phrase (7.4 MB from GitHub) and choose it, then turn on "Save by
  voice" and restart recording. More under
  [Saving by voice](#saving-by-voice).
- **CLI:**

  ```bash
  furikaerukoto save     # saves a clip and prints its path
  furikaerukoto status   # state, buffer length, memory use
  ```

  If the daemon isn't running, `save` starts it (this may show the screen picker).
  That first save fails with "recording is not running": save again once it records.
  `status` never starts the daemon.
- **Window:** "furikaerukoto" in the application menu opens the window (ADR 0008).
  The "now" tab shows the live buffer: how much is held in memory, waveforms of the
  game sound and the microphone, and buttons to save the last 30 seconds or the whole
  buffer (the hotkey saves the whole buffer). It names the screen being recorded, or says
  "your screen" if your desktop doesn't tell which one it is. If recording is paused, has failed
  or the recorder is missing, use the button on “now” to start again.
  This and “restart recording” in settings use the same fallback as Resume
  in the tray. If systemd cannot start the recorder, the app tries to run
  it itself. After an upgrade, quit and reopen furikaerukoto if the old
  app is still running.
  The clip library shows your clips with thumbnails and details and follows the
  folder as it changes. Play, copy file (to paste into a chat or upload), show in
  folder; click the name (or F2) to rename, "move to trash" (or Delete) to trash.
  "delete forever" asks first, and can't be undone.
  Clips play in the window: Space pauses, Left and Right skip 5 seconds, F is full
  screen, Esc closes. "open in default player" opens the clip in your usual player
  instead. A clip with separate tracks plays one at a time; switch between "game" and
  "mic" next to the volume.
  Renaming renames the file. `--demo` shows samples instead, and `--scheme forest` shows
  other colours without changing the setting. "settings" edits the
  [configuration](#configuration) and has "Start with the desktop". Only if Qt 6 was there at install
  time; otherwise the menu entry is hidden.
- **Clips** go to `$XDG_VIDEOS_DIR/Clips` (usually `~/Videos/Clips`) as
  `Clip_YYYY-MM-DD_HH-MM-SS.mp4` (local time; `_02`, `_03` for more in the same
  second). MP4 with HEVC or H.264 video, plus one AAC track with
  everything in it: game, voice chat and your microphone. So **whoever you send a clip to
  hears your microphone**; set `microphone = false` under `[audio]` to leave it out.
- **Editing the audio?** A mixed clip can't be split into game and microphone later. Set
  `tracks = "separate"` under `[audio]` before recording to get a track each, titled
  "System" and "Microphone"; many players then only play the first. A track that is off or
  silent for the whole clip is left out.
- **Save popup:** a small overlay at the top right of the active monitor, also over games,
  says when a clip is saved, and of which screen, or that saving failed. It needs `layer-shell-qt` and a compositor with
  layer-shell (KDE, Hyprland, Sway).
- **Notifications** say the same where the popup can't show, and when capture stops (that
  one stays until dismissed).
- **Bluetooth headsets:** using a Bluetooth headset's microphone switches the headset to
  its low-quality profile, so the microphone is not recorded if one is the default input
  when recording starts. Turn on "Bluetooth microphone" in the settings
  (`bluetooth_microphone = true` under `[audio]`) to record it anyway. If the headset becomes the default input while recording, it is recorded and
  does switch; set `microphone = false` to rule that out.
- **No microphone or audio output?** Recording works without them; clips leave that track
  out. After plugging one in, pause and resume recording to include it.
- **Logs:** `journalctl --user -u app-fyi.yoroi.Furikaerukoto.service`.

## Configuration

In the window, on the settings page, or by hand in
`~/.config/furikaerukoto/config.toml` (or under `$XDG_CONFIG_HOME`). The page changes one
key at a time and keeps your comments (ADR 0019). Every key is optional; these are the
defaults:

```toml
[buffer]
seconds = 60
# memory_cap_mb = 49     # default: (video + audio bit rate) × seconds × 1.25, in 10⁶ bytes

[video]
encoder = "gpu"          # "software": H.264 on the CPU, for GPUs without an encoder
codec = "hevc"           # or "h264"; ignored with encoder = "software"
resolution = "native"    # or e.g. "1920x1080": even sides 64–8192, scaled to fit,
                         # letterboxed if the aspect ratio differs
framerate = 60
bitrate_kbps = 5000

[audio]
system = true
microphone = true
bluetooth_microphone = false  # true: also record a Bluetooth headset's microphone
tracks = "mixed"         # one audio track with everything; "separate": one per source

[clips]
# directory = "/home/you/Videos/Clips"

[notifications]
enabled = true

[popup]
enabled = true           # the save popup overlay; applies at once

[wake_phrase]
enabled = false          # save by voice; needs the phrase's model from the settings page
model = "hey_jarvis"     # or "hey_clip_that", "video_aufzeichnen"

[appearance]
color_scheme = "indigo"      # or "mono", "forest"; applies at once
background_pattern = true    # stars, dots or sprigs behind the pages; applies at once
```

A change applies when recording next starts: pause and resume it in the tray, or use
"restart recording" on the settings page. Both clear the buffer. `[popup]` and
`[appearance]` changes apply at once. Unknown keys are errors, and values have ranges: `seconds` 5–1800, `framerate` 1–240, `bitrate_kbps`
1000–200000, `memory_cap_mb` 16–65536; `directory` must be absolute. An invalid file
puts the daemon in `error`, and `furikaerukoto status` shows the key and line.

### Saving by voice

- **Privacy:** detection runs on your computer. What the microphone hears is never sent
  anywhere and not kept beyond the replay buffer.
- **Network:** furikaerukoto uses it only for the models, and only on GitHub: when you click
  "download", "update" or "check for updates", and, if one of our own models is downloaded,
  once each time you open the window and go to the settings, to look for a newer one. If you
  only use "hey jarvis", or no phrase, it never asks by itself.
- **One phrase at a time.** A newly chosen phrase counts once recording restarts; the
  settings page says which one is being listened for.
- **Updates:** "hey clip that" and "video aufzeichnen" are our own models and will get
  better. The page offers a new version; nothing is replaced without a click, and the old
  one works until the new one is there. Restart recording to use it.
- **It hears what is recorded:** only your microphone, only while recording, and only if
  the microphone is part of the recording. With the microphone off, or a Bluetooth one left
  out, it doesn't listen; the settings page says so.
- **It makes mistakes.** Speak at a normal volume: in a small test of "hey jarvis" with one voice it heard
  all of the normal takes and missed most of the quiet ones. It can also hear the phrase
  when nobody said it, for example from speakers; that saves a clip you didn't ask for.
- **Cost:** about 4 % of one CPU core and 45 MB of memory while it listens; nothing when off.
- **The models** are kept in `~/.local/share/furikaerukoto/models/` (or under
  `$XDG_DATA_HOME`). "remove" on the settings page deletes one; removing the chosen one turns
  the feature off. Uninstalling the package leaves them there.

### No video encoder in your GPU?

Some GPUs only decode video, for example the Radeon RX 6500 XT; on NVIDIA cards the
VA-API driver does. Recording then stops with an error that says so. You can encode on
the CPU instead ([ADR 0023](adr/0023-optional-software-encoding.md)):

1. Install `gst-plugins-ugly` (Arch) or `gstreamer1.0-plugins-ugly` (Debian).
2. Choose "CPU" as the encoder on the settings page, or set `encoder = "software"` under
   `[video]`. It never switches by itself.

It costs game performance all the time while recording: about one and a half cores at
1080p60 on an i5-13600K. Set `resolution` to `"1920x1080"` or less; at 1440p60 that CPU
could not keep up once other programs kept it busy. When it falls behind, clips have fewer
frames, but picture and sound stay together. Clips are always H.264.
