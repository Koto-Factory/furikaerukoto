# Spike 0003: wake phrase detection on the microphone

- **Issue:** #109
- **Date:** 2026-12-25
- **Branch:** `spike/wakeword` (microphone tap, benchmark and recorder, never
  merged)
- **Dev system:** i5-13600K, RØDE NT-USB Mini, PipeWire 1.6.12

## Question

Can `livekit-wakeword` detect a wake phrase on the microphone reliably and
cheaply enough to save clips while gaming, and can we train our own phrase
locally?

## Answer

1. **Yes for a normal voice with headphones.** LiveKit's ready-made "hey
   jarvis" model caught 17 of 20 takes of Daniel's voice, with no false hit.
2. **sherpa-onnx is out.** It takes any phrase without training, but caught
   at most half of the takes.
3. **Listening cannot hurt the recording** when audio is dropped instead of
   queued.
4. **Our own phrase was not trained in the spike.** Daniel decided to ship
   "hey jarvis" first. It was done afterwards, see the update below.

## Detection

40 takes of one speaker, plus one minute of talking with near misses. sherpa
is shown at its most sensitive setting, chosen on these same takes (int8).

| | LiveKit, "hey jarvis" | sherpa, "save the clip" |
|---|---|---|
| Normal | 10 of 10 | 8 of 10 |
| Quiet | 2 of 5 | 1 of 5 (fp32: 2) |
| "Game" | 5 of 5 | 0 of 5 |
| The other phrase | 0 of 20 | 0 of 20 |
| Talking, 1 minute | 0 | 0 |
| Median delay after the phrase | about 0.15 s | about 0.6 s |

- sherpa on "hey jarvis": at most 1 of 20.
- Amplifying the recordings by 6 to 18 dB did not help quiet takes.
- The best score in the talking minute was 0.32. A threshold below that would
  be needed to catch every quiet take (lowest 0.24).

## Cost

48 kHz mono in pieces of 1024 samples, one thread:

| | LiveKit | sherpa (int8) |
|---|---|---|
| CPU, fed at microphone pace | 4.2 % of a core | 2.5 % of a core |
| CPU, fed as fast as possible | 1.7 % | 1.0 % |
| Memory (RSS) of the process | 43 MB, peak 50 MB | 64 MB |
| Slowest piece at microphone pace | 12.6 ms | 17.6 ms |

Microphone pace: two runs of 8 s each, not during a game. The gap to full
speed is probably the CPU clocking down between pieces; not confirmed.

## Tap

A pad probe where the level meter sits (ADR 0022), ahead of the mixer, sends
mono samples into a bounded queue. With a detector that never reads, 5 s of
recording kept 300 of 300 video frames and its audio; only the tap dropped.

## Surprises

- `livekit-wakeword` is pure Rust but builds 91 crates we do not have yet.
  The stripped test program is 17 MB; the whole daemon is 5.4 MB.
- It pins `ort` 2.0.0-rc.11, a release candidate.
- Robotic `espeak-ng` voices were useless for judging it: 5 of 16.

## Not answered

- **False alarms per hour.** One minute says nothing. LiveKit calibrates for
  0.5 per hour at the default threshold.
- **Game sound from speakers.** No game sound reached the microphone in the
  "game" takes.
- CPU use during a game, and other voices.

## Update, 2026-12-26

Saving by voice shipped in 0.2.0 ("hey jarvis") and 0.3.0 (own phrases, ADR
0025). Daniel reports that it works well in both releases.

**Own phrases can be trained locally** on the AMD GPU: "hey clip that" and
"video aufzeichnen" with Piper voices (0.0.1), then "hey clip that" again with
LiveKit's paid voices (0.0.2). None of the three has a false hit on the 41
recordings above, at any threshold from 0.5 down to 0.2. There are no
recordings of our own phrases, so their hit rate is not measured.

**Cost in the installed daemon:** about 4 % of a core over 30 s of recording,
as measured in the spike. Not during a game, and other builds were running.
The detector's thread has no name of its own; it was picked out by its load.

### Still not measured

False alarms per hour, game sound from speakers, and CPU use during a game.
Accepted as known limits; the user guide and the 0.3.0 release notes name the
false alarms.
