# 0017. Shared-memory capture fallback

- **Status:** Accepted, amended by 0023
- **Date:** 2026-12-20
- **Issue:** #93
- **Amends:** spike #6's capture path (`docs/spikes/0001-zero-copy-capture.md`
  on `spike/zero-copy-capture`), as built into `crates/capture`

## Context

Spike #6 built video capture as zero-copy only: `pipewiresrc` →
`video/x-raw(memory:DMABuf)` → `videorate` → `vapostproc` → VA-API encoder.
The capsfilter requires DMA-BUF on purpose, "so the pipeline would fail
rather than fall back silently". On the dev system (KWin, RX 7600 XT) KWin
offers ARGB DMA-BUFs with modifier `0x0200000018601b04`, which is the one RGB
modifier `vapostproc` imports there.

On Cutefish (#93) capture never starts: `no more input formats`. Measured
2026-12-20 with `pw-dump -m` (details in #93):

- The stream offers BGRA/BGRx as DMA-BUF with modifier LINEAR (`0x0`) or
  INVALID (implicit), or as shared memory.
- The pipeline asks for DMA-BUF only, every RGB format with the tiled modifier
  `0x0200000018601b04`; the only LINEAR entry is YUY2.
- The intersection is empty.

This is not about Cutefish. Any producer whose DMA-BUFs the VA driver can't
import, or that has no DMA-BUF at all, fails the same way: other
compositors, other GPUs and drivers, a stream rendered by software. Spike #6
only looked at one compositor on one GPU, so this ADR still holds even if
Cutefish changes later.

The code must not branch on the desktop (`XDG_CURRENT_DESKTOP`, session
name, portal backend). The pipeline has to take what the stream offers.

Options considered:

1. **Keep DMA-BUF only.** Capture stays broken wherever the modifiers don't
   match. `LastError` could at best explain why.
2. **Also accept LINEAR DMA-BUF.** `vapostproc` doesn't advertise LINEAR
   BGRx on this GPU, so negotiation still fails. Importing anyway would mean
   bypassing what the driver says it supports.
3. **Accept shared memory as a second choice.** `vapostproc` accepts
   system-memory BGRA/BGRx/RGBx/… (sink template), uploads it and does the
   colour conversion on the GPU. The encoder side is unchanged. OBS does the
   same: DMA-BUF with modifiers first, SHM as fallback.
4. **Renegotiate after a failed import**, as OBS also does. That only helps
   when the producer offers modifiers the driver claims but then can't
   import. That isn't the measured case, and it's more code.

## Decision

### Caps
- Both video capsfilters of the `PipeWire` source accept DMA-BUF **first**
  and system memory **second**:
  - after `pipewiresrc`: `video/x-raw(memory:DMABuf); video/x-raw`
  - after `videorate`: `video/x-raw(memory:DMABuf),framerate=F/1;
    video/x-raw,framerate=F/1`
- Nothing else in the chain changes: `vapostproc` → `VAMemory NV12` →
  `vah265enc`/`vah264enc`.
- No desktop, compositor or portal is named anywhere in the code. PipeWire
  negotiation picks the memory type from what both sides offer.

### The fallback is visible, not silent
- Spike #6 refused to fall back so that a silent CPU copy couldn't go
  unnoticed. That concern stays: once the video caps are negotiated, the
  daemon logs one line saying which path is in use, for example
  `capturing via DMA-BUF (AR24:0x0200000018601b04)` or
  `capturing via shared memory (BGRx); frames are copied to the GPU`.
- There is no D-Bus property for it in this ADR. If the UI should show it,
  a new interface member needs its own story.

### When nothing matches
- If negotiation still fails (a format `vapostproc` can't take at all),
  `LastError` says in plain words that the stream offered no format capture
  can use, not just the raw GStreamer text. Whether it also lists the
  offered formats is decided in the story. Reading the producer's formats
  may need PipeWire introspection beyond `pipewiresrc`, and a new dependency
  would go through `docs/dependencies.md` first.

### Verification
- Unit tests on `pipeline::describe` for both alternatives and their order.
- Cutefish: capture records; the log says shared memory.
- Plasma: the log still says DMA-BUF with `0x0200000018601b04`. Benchmarks
  and the spike's CPU figures (about 4 % of one core for video) don't
  regress. This is a manual check on Daniel's Plasma system: CI has no
  portal and no GPU.

## Consequences

- Capture works on producers that can't meet the GPU's DMA-BUF modifiers,
  without any desktop-specific code.
- The fallback costs more. In spike #6's control run on the same GPU, system
  memory raised our CPU from 4.3 % to 16.5 % of one core and KWin's from
  about 9 % to 21 %. That is roughly 500 MB/s of copies at 1080p60 BGRx.
  It's acceptable as a fallback, but not as the default.
- Zero-copy now depends on negotiation preferring DMA-BUF when both sides
  could do it. We list DMA-BUF first, and so does KWin. Whose order PipeWire
  follows when it intersects the two lists isn't verified yet; the Plasma
  check above settles it. If Plasma ends up on shared memory, this ADR is
  wrong as written and gets revised before merge. The log line makes the
  path visible either way.
- The pipeline-side zero-copy claim (`VideoSource::PipeWire` docs,
  `docs/dependencies.md` for `gst-plugin-va`) becomes "zero-copy when the
  stream offers importable DMA-BUFs", and those docs are updated with the
  change.
- Option 4 (renegotiate after a failed import) stays open for later if a
  real system needs it.
