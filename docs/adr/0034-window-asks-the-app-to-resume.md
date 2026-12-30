# 0034. The window asks the app to resume recording

- **Status:** Accepted
- **Date:** 2026-12-30
- **Issue:** [#155](https://github.com/Koto-Factory/furikaerukoto/issues/155)
- **Amends:** 0015 (private app methods), 0019 (who sends Stop and Start)
- **Builds on:** 0006, 0014, 0016, 0018, 0032

## Context

[ADR 0016](0016-daemon-without-graphical-session-target.md) is accepted.
Daniel confirmed it works on Plasma. The app already tries activation first,
can start a child if activation fails, warns in the tray and reaps the child.
Closing the window normally leaves the app and recording running.

The tray uses `launch::start`. The "now" and settings pages call the daemon's
`Start` themselves. They lose the fallback if the daemon goes away before the
call. There is also a gap before anyone clicks. Once the window knows the
daemon is absent, `now_view` hides the button and points the user to the tray.
Some desktops have no tray.

## Decision

### Two requests to the running app

Extend `fyi.yoroi.Furikaerukoto.App1` on `fyi.yoroi.Furikaerukoto.App`,
at `/fyi/yoroi/Furikaerukoto/App`. Both methods take no arguments and return
an empty reply on success or a D-Bus error with the reason. Keep them private.

| Action | Request | What the app does |
|---|---|---|
| App launch or tray Resume | Local | Run the common start operation |
| "now" when paused, in error or **not running** | `Resume()` | Run the same operation |
| Settings offers Start after an error | `Resume()` | Run the same operation |
| Settings offers Restart while recording | `Restart()` | Send `Stop`, then run the same operation |

Keep the existing `Restart::offer` rules and the warning about losing the
buffer. Of these two requests only Restart discards it. Send `Stop` with
`NO_AUTO_START`. An absent daemon counts as stopped. On any other stop error
or timeout, report it and do not send `Start`. Once stopped, a failed start
leaves the old buffer lost. Keep the error visible in settings even if an
intervening idle or absent state has cleared the offer. Point to Resume on
"now" when there is no longer an offer.

Show Resume on "now" for a known absent daemon. Keep connecting, unreachable
and unknown states distinct from absence. An ordinary Resume never stops
anything. The daemon already ignores `Start` while starting or recording.

Send both app calls with `NO_AUTO_START`. If there is no app, including a
standalone development window, explain that the user should launch
furikaerukoto. If an older app is still running after an upgrade and lacks
the method, ask the user to quit and reopen it. The window can still browse
clips and edit settings. It never retries a start directly or spawns either
program. No change to the CLI, `Save` activation, `ChangeSource`, background
launch, or the public daemon interface.

### One operation and one owner

Keep the request routing and result handling in plain Rust in `crates/ui`.
Use the existing `app_bus` service, app inbox and `AppHost` worker path.
A window request carries a way to reply once. The D-Bus handler awaits it
asynchronously. The app runs the work off both the Qt thread and the bus
dispatcher. The worker reports to the app even if the caller disconnects.
Keep the child handle in the app and return only success or the failure
reason to the caller.

Allow one start or restart at a time, including the initial launch. Reject
overlapping requests as busy before any stop or spawn. Ignore redundant local
Resume clicks while busy. Reject requests during shutdown and before
the app host is ready. Only Activate and Quit use the pre-Qt queue. Drop
a request that expires waiting for dispatch before it can stop recording.

1. Reuse `launch::start` with the app's connection. Only this operation sends
   the activating `Start` for these UI actions.
2. Keep `launch::classify`. Only `ServiceUnknown`, `Spawn.*` and the broker's
   activation-specific `NameHasNoOwner` qualify. A timeout, a plain missing
   owner error or a daemon failure never triggers a spawn.
3. On activation failure run the sibling daemon and allow 10 s for name
   ownership, including the bus probes. Keep the existing failed-child
   cleanup. A new daemon records on launch, so send no second `Start`.
4. Apply the outcome once through the existing tray error, warning and
   PID-based reaping path. Reply on successful `Start` or fallback name
   acquisition. On failure return the reason and show it on the requesting
   page. Clear pending controls on every outcome. The follower's `State`
   and `LastError` tell whether capture actually succeeds later.

Bound the calls from the first change. Allow 5 s for Stop and 25 s for
activation. Give Resume 40 s and Restart 45 s, including the 10 s child
wait and 5 s for dispatch and reply. Adapt `read_timer` to bound the call
future, including flagged calls (see the #156 proposal, ADR 0035).
A timeout ends the caller's wait. Work already accepted may still finish.
Never retry automatically. The screen picker has no such deadline.

## Consequences

The window gets the tray's fallback and a concrete failure reason even
without a visible tray. Closing it during a request leaves the app in charge.
The no-tray close rule (0018) still quits the app. Quit and crash still end
capture through loss of the app name, with the save grace period in 0032.
An app failure between Stop and Start can still leave recording stopped.

A standalone window loses direct Start. This also applies during a version
mismatch until the resident app is updated. Two extra private methods cost
a little more to test, but an absent or old app cannot receive half a restart.

## Alternatives considered

- **Only Resume, with Stop in the window.** Smallest change. The window
  could discard the buffer and then close or discover that Resume is
  unavailable. Keeping the sequence in the app avoids that failure.
- **Resume with a restart flag.** Same lifetime guarantees. Two named calls
  make the destructive operation explicit and use the existing no-argument
  call helper.
- **Acknowledge as soon as the request is queued.** Fits Activate and Quit.
  A failed spawn may produce no state change at all, so the requesting page
  would need another way to learn why it failed.
- **Share the launcher with the window or retry there.** This splits child
  ownership, warnings and cleanup across processes. A second attempt after
  a lost reply could also race an accepted start.

## Implementation and verification

1. First demonstrate the missing button and the failed window path on
   `PrivateBus`, whose activation service exits unsuccessfully. Exercise
   both page actions through the real private interface. Record the failing
   results before changing the implementation.
2. Test the request and outcome rules, then connect the app worker and both
   callers. Use `launch::start_with` to count app spawns. Verify exactly one
   fallback, continued ownership after disconnecting the window, the warning,
   child exit and retry. Use `TestDaemon` for the working path and Stop order.
3. Cover disappearance between Stop and Start, failed Stop, a silent owner,
   an old or missing app, concurrent clicks and fallback failure. Check that
   the UI reports the error and no unintended launch occurs.
4. Update the ADR amendment links, process diagram, private bus table and
   guide. Check both buttons, the tray warning and window close on a desktop.
   A private bus cannot verify the compositor or systemd environment.
   Keep the best-effort logging from #189 and leave #190's picker cleanup
   independent. Once Daniel merges #155, use that main for #156.
