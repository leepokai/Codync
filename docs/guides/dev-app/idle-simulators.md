---
description: Read when a worktree's iPhone simulator was shut down, or stays open though nobody uses it, or before you change when that happens.
---

# Idle iPhone simulators

An open simulator holds 6 to 9 GB of memory, and a third one makes a Mac with 32 GB warn that it runs out. So a worktree's own one (`Codync <sandbox name>`) is **shut down once nobody has used it for 10 minutes**, and what tests on it opens it again. Its apps, sign-in and pairing stay. What ran in it has ended: launch the app again.

Nobody has to stop a simulator after a test, or start one before the next. `tools/open-simulators.mjs` does it, and `IDLE_MINUTES` there is the one place that says how long. `CODYNC_SIMULATOR_IDLE_MINUTES=<n>` in front of a command that opens or uses it (`start`, `serial`, a flow run) sets another time, which that simulator keeps until it is opened anew, and `0` leaves it open.

## What counts as a use

| What | The simulator is in use |
| --- | --- |
| A flow run (`tools/maestro-run.mjs`), a test through `tools/xcodebuild.sh` that names its udid, the iPhone's pictures | From its turn in the [queue](../working-together.md#heavy-work-takes-turns) to its end, however long that takes: it is never shut down under one of these |
| `maestro` or `xcodebuild` started without those scripts, on its udid or name | While it runs |
| `node tools/ios-simulator.mjs start` or `serial`, `npm run phone-account -- --ios`, a `simctl` command Claude Code runs (its [hook](../clean-code/lint-rules.md) sees it) | At the moment it begins |
| Any other process with its udid or name in its command line, such as another agent's `simctl` | At the moment it began, if it still runs at the next look, 15 seconds later at most |

By hand, only the start of a command counts, so that a forgotten `log stream` doesn't keep a simulator open. So a single command by hand that takes over 10 minutes may lose its simulator, and an agent without the hook is seen only by what still runs at a look or by its `serial`. Both cost opening it again and nothing else.

An app left running in it doesn't keep it open. Asking about it again and again can: `grep <udid>` in a loop, or `simctl list` from its checkout in Claude Code.

The hook takes a `simctl` command that names no simulator (`simctl io "$SIM" …`) for one on that of the checkout it starts in, `Codync <its folder>`, unless another udid stands in it. So write the udid or the simulator's name in the command when it starts elsewhere and does `cd` first, or when the sandbox has a `--name` of its own: otherwise it counts as no use, and you aren't told that the simulator was shut down.

## What stays open

- One opened with `--window`, since somebody looks at it. `stop` closes it, and so does [the clean-up](cleaning-up.md) once its sandbox no longer runs.
- Any simulator that isn't named `Codync …`: yours are never touched.
- Every simulator in CI, which goes with its runner.

## One that was shut down

`tools/maestro-run.mjs` opens it once the run has its turn, not while it waits; so do `npm run phone-account -- --ios` (without a udid after it) and an Xcode test. Otherwise `node tools/ios-simulator.mjs start` does.

A flow run then begins about half a minute later than on one that is open: the simulator is up within 3 seconds, and Maestro takes 27 to 37 seconds to reach it for the first time, against 7 (measured on the Mac mini on 2026-12-31, three and two runs). That is why it isn't shut down right after each test.

Claude Code's hook refuses a `simctl` command that asks something of one, and says when and why it was shut down and what opens it: simctl's own errors don't, and a screenshot waits a minute first ("Timeout waiting for screen surfaces"). It lets `booted` through, which may mean another one. Without the hook, `node tools/ios-simulator.mjs serial` says the same.

Both know only of one that was shut down for want of use. They say nothing, and `serial` prints an empty line, after `stop`, after a test for which Xcode opened it (Xcode closes it again as the test ends) and after a flow run that failed to open it.

## How it works

- When each was last used and how long it may stay unused are in the `simulators` table of the queue's file (`tools/queue-db.mjs`), so every worktree sees them. One that was shut down and then deleted past `ios-simulator.mjs`, as [the clean-up](cleaning-up.md) does, leaves its row there until a new one of its name is opened.
- Each open one, unless it is to stay open, has one process that looks after it and ends with it: `node -e import(process.env.LOOKS_AFTER)… // Codync <name>` in `ps`. It holds no place in the queue, and works in no worktree, so none is kept because of it. There is nothing to install and nothing that starts with the computer. What goes wrong with one is in `~/.cache/codync-maestro/simulators.log`.
- Before it shuts one down it marks it as being closed and looks once more. A run that wants the simulator meanwhile waits and opens it again, and a mark whose process died counts for nothing.
- One opened past these scripts, by an older checkout or a bare `simctl boot`, has no such process. It stays open until the clean-up stops it, or until a newer checkout's `start`, `serial` or run on it has it looked after.
