---
description: Read before you change how a workflow script runs, survives a restart, is limited or shares the computer. Proposed.
---

# How a script runs

Part of [workflows, version 2](../workflows-v2.md). Proposed.

## Contents

- [Why the runner changes](#why-the-runner-changes)
- [One live process per run](#one-live-process-per-run)
- [The journal](#the-journal)
- [Restart, stop, retry, edit](#restart-stop-retry-edit)
- [Timers](#timers)
- [Budget](#budget)
- [Limits](#limits)
- [Steps at once](#steps-at-once)
- [What was measured](#what-was-measured)

## Why the runner changes

Today a script runs again from its first line each time a step ends, and a call finds its answer by its **number**
(`host/src/workflows/script_run.rs`). That holds only while calls come in the same order every time. In a pipeline that
streams, the order depends on which item finished first, so the numbers would point at other calls. Today's `pipeline` avoids this by
waiting for all items after each stage, which is not what Claude's does. A script of 1,000 steps would also run
1,000 times.

## One live process per run

```mermaid
sequenceDiagram
  participant H as Host
  participant C as Script (child process)
  participant A as Agents
  H->>C: script, args
  C->>H: call 1, call 2
  H->>A: start both
  A-->>H: 2 is done
  H->>H: journal: 2 settled
  H->>C: 2 settled
  C->>H: call 3
```

- The child is today's `codync-host workflow-script`, with the same engine and memory limit, kept open. It speaks lines of
  JSON: `call`, `phase`, `log`, `return` out, `settled` in.
- `parallel`, `pipeline`, `phase`, `log` and `budget` are a small script loaded before the user's. Only `agent`,
  `workflow`, `approval`, `output` and timers reach the host.
- **A slice** is what runs between two answers. The host kills a child whose slice takes over 2 seconds, so a runaway
  loop or regular expression ends that run and nothing else.
- A waiting child does nothing. After 10 minutes of waiting it is stopped, and replayed when the next answer
  comes, so a run that waits overnight on an approval holds no memory.

## The journal

Two kinds of rows, in the order they happened, in the computer's database:

| Row | Holds |
|---|---|
| `called` | number, kind, a hash of the prompt and options, the step it became |
| `settled` | the call's number, its value or `null`, tokens so far |

A script has no clock, no chance and no files, so **the same answers in the same order lead to the same calls**.
Replay is therefore: start a child, give it the settlements in their order, and check that each call it makes has the
hash the journal has. One that doesn't stops the run with `This script didn't repeat itself`; it is never guessed past.

`called` is written before the agent starts and `settled` before the child is told, so no answer is lost between.

## Restart, stop, retry, edit

| What | Then |
|---|---|
| Host restarts | A new child replays the journal. Calls without a settlement: a step whose session can be picked up goes on in it, as [a turn cut off by a restart](../../features/agent-fallback/every-place.md) does; another starts again, told to look at what is done |
| Stop | Agents are stopped, the child killed. The run reads **Stopped** and can go on |
| Skip one step | That step gives `null` |
| Retry | The run goes on from its journal; failed steps run again |
| Script edited, run again from here | Settlements are reused up to the first call whose hash differs; it and every later one run again, as in Claude |

A step that had effects may run twice after a crash. The prompt says so to the agent; nothing can promise more.

## Timers

`setTimeout` is a call whose settlement is the time being up. The host keeps the hour it is due, so a restart neither
loses nor restarts it. `clearTimeout` drops it. With this, `after-code-change.js` keeps the limits it sets itself.

## Budget

`budget.total` is the run's own setting (none by default). `spent()` counts the tokens agents report, as of the last
settlement, so a replay reads the same numbers. Past the total, `agent()` throws, as Claude's does. An agent that reports no tokens counts as 0, and
the run says that its count is incomplete.

## Limits

| | Today | Version 2 |
|---|---|---|
| Script | 65,536 bytes | 524,288 characters |
| Steps in a run | 100 | 1,000 |
| Items in one `parallel` or `pipeline` | 64 | 4,096 |
| Pipeline stages, phases | 8, 20 | none of their own |
| Time | 2 s per replay | 2 s per slice |
| A step | 1 hour | none; `stallMs` of silence |
| Memory | +128 MiB | the same |
| Loop turns, recursion, stack | 10,000, 64, 1,024 | none, 512, 10,240: the slice's time is the guard |

The canvas keeps its own limits (200 nodes, 20 passes).

## Steps at once

A setting of the computer, **Workflow steps at once**: 6 unless set, 1 to 16. It counts agents that work, over all
runs; the rest wait in the order they were called, and runs take turns.

It is apart from a bot's `maxThreads`. That number says how much of a bot's own work the user wants side by side, and a
run of 30 steps would fill it and hold up the chat's tasks. A run started by a bot takes none of its places. The
user's brake near a usage limit holds for steps as it does for threads.

## What was measured

A throwaway program, not in the repository, on a Mac mini, 2026-12-26: boa 0.21.1 kept alive for the whole script, hooks
as above, made-up answers settled in a seeded random order, against the same in Node.

| Check | Result |
|---|---|
| Our three scripts unmodified, 6 orders each | 18 of 18 traces equal to Node's |
| Reading each script and its first slice | 2.6 to 5.3 ms |
| Slowest later slice | 0.34 ms |
| 12 items through 3 streaming stages, then a loop (51 calls), 5 orders | equal to Node's; two orders give two traces |
| Cut after 3, 11, 20, 33 and 45 answers, then the same order again in a new process | the same calls up to the cut, 25 of 25 |
| `/^(a+)+$/` on 34 letters | still busy after 3 s, ended by killing the child |

So today's number-matching would break on a streaming pipeline, and replay in the order of settling holds.
