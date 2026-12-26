# 0032. Running saves delay the daemon's exit

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #163
- **Amends:** 0014 ("Lifetimes": the daemon exits when the app quits), 0016
  ("Consequences": a daemon started by the app never outlives it)

## Context

ADR 0014: when the app quits or crashes, the daemon stops capture and exits
with status 0. A save that was still being written ended with it. The buffer
is gone by then, so the clip was lost: in a test with a save requested
0 to 3 ms before the quit, 20 of 80 clips.

## Decision

- When the app quits, the daemon still stops capture and closes the screen
  cast at once.
- It then lets the saves that were requested before finish and report their
  result (reply, signal, notification), and exits with status 0 after that.
  It waits at most 60 s after a quit, as long as the app waits for an answer
  to `Save`.
- If the app is back when the saves are done, the daemon does not exit. The
  new app has reached this daemon with `Start()`, so exiting would end its
  recording. The daemon goes on following the app. If the app is back before
  capture has been stopped, recording just goes on.
- An app that is back and quits again during the wait stops capture at once
  again.

## Consequences

- Quitting the app no longer cuts off a running save. Without one, the daemon
  exits about as fast as before.
- The daemon can outlive the app, normally by well under a second and at most
  by about 60 s after the last quit. It does not record in that time.
- After 60 s an unfinished save is lost, and only the log says so.
- Ending the daemon with a signal (`systemctl --user stop`, logout) still
  ends running saves.

## Alternatives considered

- **Exit anyway when the app is back:** keeps 0014's wording, but ends the
  recording of an app the user has just started. Rejected.
- **No limit:** a save on a disk that hangs would keep the daemon for ever.
  Rejected.
