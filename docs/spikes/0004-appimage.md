# Spike 0004: AppImage with GPU encoding and portal identity

- **Issue:** #165
- **Date:** 2026-12-26
- **Code:** `spikes/appimage/`, `crates/capture/examples/appimage_probe.rs` on
  `spike/appimage` (throwaway)
- **System:** Plasma on Wayland, RX 7600 XT, Mesa 26.3.3, libva 2.24.1,
  PipeWire 1.6.12, GStreamer 1.28.10
- **In the AppImage (Debian 13):** GStreamer 1.26.2, PipeWire client and
  plugin 1.4.2, Qt 6.8.2, layer-shell-qt 6.3.4

## Answer

**Not with Debian 13's libraries.** The AppImage starts, gets its app ID and
the user's permission, and encodes on the GPU, but it cannot record the
screen: PipeWire plugin 1.4.2 fails against this desktop. The packaging itself
is not the obstacle. A newer PipeWire plugin should fix it; that is not tested.

## Results

| Criterion | Result |
|---|---|
| Built in a Debian 13 container | Yes, 146 MB (376 MB unpacked). Packed in an Arch container, see below. |
| `vah265enc` with the host's driver and the **bundled** libva | **No.** Mesa exports only `__vaDriverInit_1_24`; libva 2.22 finds no driver. |
| The same with the **host's** libva | Yes: 300 frames, 2560x1440, from a test source |
| `Registry.Register` | Passed: the portal went on to the picker, and later runs reused the token. |
| Portal finds a new `.desktop` file without a restart | **Not shown.** The installed package already provides the ID. |
| Screen recording | **No:** `unhandled format`, see below |
| Daemon without the systemd unit (ADR 0016) | Yes, on a private bus |
| Clip complete when the app quits during a save | Not tested with a real save. The mount lasts until its last process ends: a test encode wrote all 600 frames after the main process had quit. |
| Window | All three tabs render offscreen with demo data |
| Tray | The icon registers with Plasma. Menu and clicks not tested. |
| Save popup | **No:** layer-shell-qt 6.3.4 has no `wantsToBeOnActiveScreen` |
| Clip player | Not tested |
| `save`, `status` | Reach the daemon through the AppImage |
| Start time | About 4 s for GStreamer at every start; under 0.2 s from the second start with a stable path. Measured on a heavily loaded PC. |
| Oldest glibc | 2.39 by symbol versions (GLIBCXX 3.4.32). Not run on such a system. |

## Why recording fails

The compositor's format arrives twice. `pipewiresrc` 1.4.2 clears
`possible_caps` once the first is negotiated (`gstpipewiresrc.c:1022`). The
second, identical format then has nothing to match, and
`handle_format_change` reports `unhandled format`. 1.6.12 keeps
`possible_caps` until the element is finalized. The installed package records
on the same desktop with 1.6.12.

Not checked: why the format is sent twice, and whether recording works on
Debian 13 itself, where the PipeWire server is 1.4 too.

## Surprises

- **An installed package takes over.** The app calls `Start()` over D-Bus
  first, so next to an installed package the AppImage's app got
  `/usr/bin/furikaerukoto-daemon`. For the test the bundled daemon was started
  by hand first.
- **GStreamer rescans its plugins at every start,** because the mount path
  changes. A link with a fixed path avoids it, but a second start (`save`)
  must not point it at its own, short-lived mount.
- **Programs started from the AppImage inherit `LD_LIBRARY_PATH`.** `grep`
  already warned about the bundled `libpcre2`.
- **`appimagetool` needs `file`,** which is not an approved package. It ran in
  the existing `archlinux:latest` image instead.
- **No blur behind the popup:** Debian 13's `wayland-protocols` is too old.
- **The Debian 13 package probably has no save popup either,** as it uses the
  same layer-shell-qt. Not checked.

## Recommendation

Do not ship an AppImage built on plain Debian 13. If we still want one, first
repeat only the recording test with a newer PipeWire plugin and layer-shell-qt.
A newer base distribution gives both, but raises the oldest glibc and so
shrinks the group an AppImage is for; building them ourselves keeps glibc 2.39
but means maintaining them.

If that works, an ADR has to decide:

1. the base system and the oldest supported glibc
2. libva from the host, everything else bundled
3. writing the `.desktop` file on first start, and removing it (ADRs 0005, 0010)
4. starting the bundled daemon even when a package is installed
5. autostart through `$APPIMAGE`, not the program's own path
6. a stable plugin path, and a clean environment for programs we start
7. what the runtime's LGPL libfuse asks for when we distribute it
