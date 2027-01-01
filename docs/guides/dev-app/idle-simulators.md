---
description: Read when a worktree's iPhone simulator was shut down, stays open though nobody uses it, or a command waits for a place for one, when you need another iPhone or iOS than it has, or before you change when any of this happens.
---

# Idle iPhone simulators

An open simulator holds 6 to 9 GB of memory, and a third one makes a Mac with 32 GB warn that it runs out. So a worktree's own one (`Codync <sandbox name>`) is **shut down once nobody has used it for 10 minutes**, and what tests on it opens it again. Its apps, sign-in and pairing stay. What ran in it has ended: launch the app again.

Nobody has to stop a simulator after a test, or start one before the next. `tools/open-simulators.mjs` does it, and `IDLE_MINUTES` there is the one place that says how long. `CODYNC_SIMULATOR_IDLE_MINUTES=<n>` in front of a command that opens or uses it (`start`, `serial`, a flow run) sets another time, which that simulator keeps until it is opened anew, and `0` leaves it open until [another needs its place](#how-many-are-open-at-once).

## What counts as a use

| What | The simulator is in use |
| --- | --- |
| A flow run (`tools/maestro-run.mjs`), a test through `tools/xcodebuild.sh` that names its udid, the iPhone's pictures | From its turn in the [queue](../working-together.md#heavy-work-takes-turns) to its end, however long that takes: it is never shut down under one of these |
| `maestro` or `xcodebuild` started without those scripts, on its udid or name | While it runs |
| `node tools/ios-simulator.mjs start` or `serial`, `npm run phone-account -- --ios`, a `simctl` command Claude Code runs (its [hook](../clean-code/lint-rules.md) sees it) | At the moment it begins |
| Any other process with its udid or name in its command line, such as another agent's `simctl` | At the moment it began, if it still runs at the next look, 15 seconds later at most |

By hand, only the start of a command counts, so that a forgotten `log stream` doesn't keep a simulator open. So a single command by hand that takes over 10 minutes may lose its simulator, or over 5 when [another needs its place](#how-many-are-open-at-once), and an agent without the hook is seen only by what still runs at a look or by its `serial`. Both cost opening it again and nothing else.

An app left running in it doesn't keep it open. Asking about it again and again can: `grep <udid>` in a loop, or `simctl list` from its checkout in Claude Code.

The hook takes a `simctl` command that names no simulator (`simctl io "$SIM" …`) for one on that of the checkout it starts in, `Codync <its folder>`, unless another udid stands in it. So write the udid or the simulator's name in the command when it starts elsewhere and does `cd` first, or when the sandbox has a `--name` of its own: otherwise it counts as no use, and you aren't told that the simulator was shut down.

The hook that runs is the one of the checkout the session started in, not of the worktree it works in; in a bot's chat it is the one of the project's folder ([hooks](../../features/project-agent-settings.md#hooks)). While that checkout is from before all this, `simctl boot` goes through, a short `simctl` command counts as no use, and you aren't told that a simulator was shut down. Bring it up to `dev`. Until then open one with `start`, and run `serial` every few minutes while you work by hand.

## What stays open

- One opened with `--window`, since somebody looks at it. `stop` closes it, and [the clean-up](cleaning-up.md) deletes it with its worktree's sandbox.
- Any simulator that isn't named `Codync …`: yours are never touched.
- Every simulator in CI, which goes with its runner.

## How many are open at once

One for every 16 GB of memory, and at least one, so **two on a Mac with 32 GB**. As many phones [run flows at once](../test-stack/maestro.md#several-runs-at-once). `phoneLimit` in `tools/open-simulators.mjs` says so, and the times this page names are set beside it. `CODYNC_MAX_PHONES=<n>` in front of a command sets another number, and CI has no limit on open ones.

Whatever opens a simulator gets its place in the queue together with its turn: `node tools/ios-simulator.mjs start`, a flow run, an Xcode test that names its udid, the pictures. One whose simulator is open already needs none. When all places are taken, a **spare** one is shut down first, the one unused for longest. When none is spare, the command waits and says for which:

```
Waiting for a place for its simulator, since 2 can be open at once here: Codync a (a (ios) runs), Codync b (used at 12:05, can be shut down from 12:10).
```

A simulator is spare 5 minutes after it was last used by hand, or was opened, and 1 minute after a test on it. These are never shut down for another, though they take a place:

- one a run in the queue is on
- one opened with `--window`, and any that isn't named `Codync …`. If they take every place, the worktrees still have one between them, so three can be open here.
- one opened past these scripts, by an older checkout or a bare `simctl boot`, since nobody knows when it was used. Take `dev` in there, or stop it when it's yours: `node tools/ios-simulator.mjs stop`.

A wait ends, and is in nobody's way:

- Who waits for a place holds no other: builds go on, and so do tests on the simulators that are open. A job whose own test waits, such as an Xcode test in `run-long.py`, gives its place back until that test gets both.
- They get a place in the order they came, a test as of when the job that started it came. The simulator the first one is about to get is kept for it, so a later test on that one waits too.
- A simulator isn't shut down for a later run while a test that came first waits for something else to start on it.
- A wait can outlast an agent's command, and one that is cut off starts over at the end of the queue. So start it [through `run-long.py`](../clean-code/waiting.md#waiting-for-anything-else), as the waiting line says.
- It can outlast a test's own limit too. [The iPhone reconnect test](../test-stack/host-tests.md#the-iphone-reconnect-test) gives its phone ten minutes to pair, and the phone's part waits for its place within them (read from the code, not tried). Run it again when that happens.

Claude Code's hook refuses `simctl boot` and `simctl bootstatus -b`, which open one past all this, and names `start`. That opens the simulator that has the name, and makes an iPhone 17 on the newest iOS when none has. So for another iPhone or an older iOS, make one yourself (`xcrun simctl create "Codync <name>" <device type> <runtime>`) and open it with `start <name>`. Delete it with `delete <name>` when you are done: with no sandbox or worktree of that name, [the clean-up](cleaning-up.md) takes it only after a day without use.

More than the limit can still be open, since these wait for no place:

- an Xcode test that names its simulator (`name=…` in `-destination`) and not its udid. That simulator counts only once it is open, so give the udid.
- a script you wrote, which the hook doesn't see into. Have it open its simulator with `start` too.
- a checkout from before this limit. Its runs can also overtake those that wait for their phones here, which it doesn't see. Take `dev` in there.
- a simulator of another device set (`simctl --set`), which neither the hook nor the limit sees. No script here uses one.

## One that was shut down

`tools/maestro-run.mjs` opens it once the run has its turn, not while it waits; so do `npm run phone-account -- --ios` (without a udid after it) and an Xcode test. Otherwise `node tools/ios-simulator.mjs start` does.

A flow run then begins about half a minute later than on one that is open: the simulator is up within 3 seconds, and Maestro takes 27 to 37 seconds to reach it for the first time, against 7 (measured on the Mac mini on 2026-12-31, three and two runs). That is why it isn't shut down right after each test.

Claude Code's hook refuses a `simctl` command that asks something of one, and says when and why it was shut down and what opens it: simctl's own errors don't, and a screenshot waits a minute first ("Timeout waiting for screen surfaces"). It lets `booted` through, which may mean another one. Without the hook, `node tools/ios-simulator.mjs serial` says the same.

Both know only of one that was shut down for want of use or to make room for another. They say nothing, and `serial` prints an empty line, after `stop`, after a test for which Xcode opened it (Xcode closes it again as the test ends) and after a flow run that failed to open it.

## How it works

- When each was last used, whether by a test, and how long it may stay unused are in the `simulators` table of the queue's file (`tools/queue-db.mjs`), so every worktree sees them. One that was shut down and then deleted past `ios-simulator.mjs`, as [the clean-up](cleaning-up.md) does, leaves its row there until a new one of its name is opened.
- Each open one, unless it is to stay open, has one process that looks after it and ends with it: `node -e import(process.env.LOOKS_AFTER)… // Codync <name>` in `ps`. It holds no place in the queue, and works in no worktree, so none is kept because of it. There is nothing to install and nothing that starts with the computer. What goes wrong with one is in `~/.cache/codync-maestro/simulators.log`.
- Before it shuts one down it marks it as being closed and looks once more, and so does a run that makes room for its own. A run that wants the simulator meanwhile waits and opens it again, and a mark whose process died counts for nothing.
- `tools/simulator-places.mjs` decides who may open one and which is shut down for it. Runs that wait for their phones are in a table of their own in the queue's file (`held`): an older checkout reads only `runs`, and would let no build past them.
- The queue's file also keeps the ports of [Maestro's drivers](../test-stack/maestro.md#what-the-runner-keeps-apart) apart. So a trial of these scripts with a file of its own (another `HOME`) needs other ports than `DRIVER_PORT` in `tools/maestro-phones.mjs` gives: one got the port of another worktree's run on 2026-12-31, and its Maestro looked at that one's phone.
- One opened past these scripts, by an older checkout or a bare `simctl boot`, has no such process. It stays open, and keeps its place, until a newer checkout's `start`, `serial` or run on it has it looked after, or until somebody stops it. The clean-up does so only for one whose sandbox no longer runs.
