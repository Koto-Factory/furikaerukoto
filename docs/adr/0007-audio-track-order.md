# 0007. Audio track order when a source is off or silent

- **Status:** Accepted, amended by 0019 (proposed)
- **Date:** 2026-12-13
- **Issue:** #53
- **Amends:** 0003

## Context

ADR 0003 fixes the track order (1 video, 2 "System", 3 "Microphone") and
makes that order the contract if players don't show track titles. Two
things break a fixed position:

1. The config (#16) lets the user switch either audio source off. A clip
   then has no track for it.
2. A source can deliver nothing for the whole clip window (sink suspended,
   no microphone). The remux skips empty tracks, so the microphone moves
   up to track 2 in that clip.

Spike #6 answered 0003's open question: `mp4mux` writes the titles, and
`ffprobe`, players and editors that list tracks show them.

## Decision

- Tracks appear in the order video, system audio, microphone, **leaving
  out** any audio track that is switched off or has no packets in the
  clip. No silent placeholder tracks are written.
- The **track title** ("System", "Microphone") is the contract that says
  which audio is which. The position is only the order among the tracks
  present.
- With both sources on and working, the layout is exactly 0003's.

## Consequences

- A clip never contains a track that is silent only because it is a
  placeholder; files stay as small as the content.
- Tools that pick audio by index alone may take the microphone as the
  first audio track when system audio is off or silent. Users who rely on
  positions must keep both sources on.
- No extra encoder runs for a disabled source.

## Alternatives considered

- **Silent placeholder tracks** (encode silence for a disabled or idle
  source): keeps positions fixed, but costs an AAC encoder per disabled
  source all the time and ships a track the user switched off. Rejected.
- **Keep position as the contract and forbid disabling sources:** removes
  a config option (#16) users want for privacy. Rejected.
