---
description: Read when a spec, flow or test passes here and fails on CI, or fails now and then, or before you add a wait.
---
# Flaky tests

## Wait for an event, never for time

No e2e waits on time. `tools/repo-lint.mjs` (`fixed-sleep`) rejects a `sleep`, `setTimeout`, `SystemClock.sleep` or `delay` in the e2e scripts, `apps/maestro` helpers, `apps/desktop/e2e` and Android instrumented tests, and ESLint rejects `waitForTimeout`: wait for the event instead (`expect.poll`, `frames(page, n)`, Maestro `extendedWaitUntil`, `until(check, {timeout})` from `tools/until.mjs`, `pollUntil` in the Android tests). A sleep that is a poll interval, or a duration the product needs, says why on a `sleep-ok: <reason>` comment. Maestro's `waitForAnimationToEnd` is allowed: it returns as soon as the screen is still.

Four Maestro rules come from the iPhone flows' failures on CI: a flow never waits for a notice that shows for a moment, such as `Copied` (1.5 s, less than one screen read on a busy CI phone; `maestro-transient-text`), and checks what the action did instead (the paste that proves a copy); and an `extendedWaitUntil` for something to show gives it at least 10 s of its own (`maestro-short-wait`): it returns as soon as it shows, so the budget costs a pass nothing, while 5 s was too short on a CI phone. Its own, because Maestro counts a `timeout` from the last action (a tap, typing, a launch, a script), not from the step: of two waits in a row the second gets only what the first left, so its `timeout` is the first one's plus its own time. `group-task.yaml` had 30 s twice, and on a slow Mac its second wait gave up after 5 s. And a flow that has just started the app waits for the bot it made before tapping it (`maestro-first-tap`; `subflows/bot-list.yaml` does both, with a minute): the list comes once the app has reached its computer, while a tap alone looks for 17 s, too short for three flows in two CI runs (2026-12-22) and for a computer that runs several phones at once. And a flow that sends starts the iPhone app with the App Store's rating window off (`maestro-rating-window`, [review invitation](../../features/review-invitation.md#testing)): it comes up after a few messages on that phone, whichever flows sent them, over whatever the flow taps next. A probe that may find nothing is `optional: true`; a shorter wait the flow needs says why on a `wait-ok: <reason>` comment.

## Causes met before

What made specs fail on CI and pass here, and what now stands in its way (counts from the 46 failed `desktop-e2e` runs of 2026-11-30 to 2026-12-02):

| The spec | Read |
|---|---|
| Fails after another spec, or on rows, prefs or logins it didn't make | [Leftovers](flaky/leftovers.md) |
| Clicks, drags or presses a key and nothing happens | [Clicks and keys](flaky/clicks.md) |
| Reads a value, a log or a saved draft and finds the old one | [Early reads](flaky/early-reads.md) |
| Times out at a screenshot | [Screenshots](flaky/screenshots.md) |
| Fails only on one computer or runner: accounts, database, Docker, speech | [The machine](flaky/machine.md) |

## Retries

A new or edited spec or flow is [burned in](burn-in.md) on its own pull request, so it shows flaky there. A retry is never the fix: CI runs a failed spec once more (`retries` in `playwright.config.ts`) so one hiccup doesn't hold a pull request, and the run's summary lists a spec that passed then as `flaky`. A shard's job summary names the flaky specs of its run. [The ranking](ranking-flaky-tests.md) says which tests are flaky now; a failing shard's uploaded `desktop-e2e-report-<shard>` holds each failure's trace.
