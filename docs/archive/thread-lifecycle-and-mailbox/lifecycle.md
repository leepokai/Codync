---
description: Read when you ask why a thread has phases beside its task's status, or which states, transitions and dev server rules were proposed for it.
---
# The lifecycle of a thread, as designed

The design of 2026-12-04 as it was written: "today" is that day. What was built of it and what was dropped: [the plan](../thread-lifecycle-and-mailbox.md#parts). How phases work now: [work](../../features/work.md#phases-and-whose-move-it-is).

## Contents

- [Words](#words)
- [The two axes](#the-two-axes)
- [State diagram](#state-diagram)
- [Transitions and who triggers them](#transitions-and-who-triggers-them)
- [What is kept at each stage](#what-is-kept-at-each-stage)
- [Waiting / background: a phase, not a status](#waiting--background-a-phase-not-a-status)
- [Dev servers when a task ends](#dev-servers-when-a-task-ends)

## Words

- **Task status**: the box's, saved, on the wire (`waiting` / `working` / `needsYou` / `done` / `failed` /
  `stopped`). Unchanged by this plan except where named.
- **Phase**: what the thread's worker is doing for a working or ended task (below). Saved on the task, so a host
  restart and the sweep read it instead of guessing.
- **Mailbox**: the thread's **inbox** (what the chat, the user and the host send it) and **outbox** (what it sends
  the chat). One row per item in a new `mail` table, pointing at the transcript entry it is (no second copy of the
  text, as [talking to a thread](../../features/work.md#talking-to-a-thread) requires), with a delivery state.

## The two axes

Task status stays as it is. The phase is new:

| Phase | Agent process | Session | Prompt cache | Exits by |
| --- | --- | --- | --- | --- |
| `turn` | running, a turn runs | open | warm | the turn ends |
| `background` | running, no turn; work it started runs (reported `Event::Task`, or a detached process that doesn't listen) | open | warm, then aging | the work ends (agent's own turn, or the host's report request), the task stops, the agent dies |
| `awaiting` | running, then stopped at its idle stop (as today for a held thread: session resumable); the thread waits on someone: a card (`needsYou`), an `ask_chat` question, a usage limit, a sign-in, the network | open / resumable | aging | the answer (an inbox item, `wake` if the agent stopped), the card's timeout, the limit's reset, an unanswered question's expiry (24 h: a `host` item tells the thread it went unanswered) |
| `settling` | running, no turn, nothing runs, task still working and no report | open | warm | its report (one host request), else `failed` (`NoReport`) at its deadline |
| `grace` | running, task ended | open | warm | a follow-up (→ `turn`), or its timer (→ `stopped`) |
| `stopped` | none | resumable (`session/load`/`resume`) or lost | cold past its TTL | an inbox item that wakes it (→ `turn`), archive |
| `parked` | none, thread bot in `parked_threads` | kept on disk | cold | `threadKeepDays`, or a message (unpark, as today) |

Detach isn't a phase: while its agent sits in its shim (`shim::Kept`, no host attached) the task keeps its saved
phase, and the next host adopts the agent into it (see [detach](../thread-lifecycle-and-mailbox.md#idle-stop-detach-and-kill)).

Legal cells (anything else is a bug the host logs and fixes on the spot, `thread_phase_invalid`):

| Task status | Phases |
| --- | --- |
| `waiting` | none (no thread yet), or `stopped` for a task set aside or cut in on |
| `working` | `turn`, `background`, `awaiting`, `settling` |
| `needsYou` (derived) | `awaiting` with an open card |
| `done` / `failed` / `stopped` | `grace`, `stopped`, `parked` |

The rule that removes the "lost" class of bugs: **a working task always has a phase with a way out that the host
owns** (a timer, an inbox item, a deadline). The one exception is `background`, which ends when its work does and
has only the watchdog behind it ([decided](../thread-lifecycle-and-mailbox.md#decided)). "Working, agent at rest, nothing runs" isn't a
resting place: it is `settling`, entered the moment the turn ends, and the host asks for the report once, right then,
not 30 minutes later.
The hourly sweep stays, but only as an invariant check: a working task it finds with no live phase is a bug report
(`work_finished error: lost` plus `thread_phase_invalid`), not a normal path.

## State diagram

```
  add_task / startThread / routine run / bot request
                      │
                      ▼
                 ┌─────────┐ ◄──── steer now / cut in / replace / restart cut-off (once) ─────┐
                 │ waiting │ ◄──── retryWork (from failed / stopped)                         │
                 └────┬────┘                                                                │
                      │ dispatcher: a seat, `after` done, usage ok                          │
                      ▼                                                                     │
 ┌───────────────────────────────────── working ───────────────────────────────────────────┴──┐
 │                                                                                             │
 │   turn ──turn ends, its work still runs──► background ──work ends──► turn (agent's own /   │
 │    ▲ │                                         │                    host report request)   │
 │    │ ├─card / ask_chat / limit / sign-in──► awaiting ──answer (inbox)──► turn              │
 │    │ ├─turn ends, nothing runs, no report──► settling ──report──► (ends, below)            │
 │    │ │                                                  └─deadline──► failed (NoReport)    │
 │    │ └─host stops (restart/reinstall): agent left in its shim, phase kept, next host adopts │
 │    └──── inbox item: tell_thread / user message / answer (now: steer, next: queue) ─────────┤
 └───────┬───────────────────────────┬───────────────────────────────────┬────────────────────┘
         │ report_task, or turn end  │ agent failed / ended early /      │ stopWork,
         │ with its report           │ no report / background lost       │ steer_task stop
         ▼                           ▼                                   ▼
       done                       failed                              stopped
         └──────────────┬────────────┴───────────────────┬──────────────┘
                        ▼                                 │
              grace: agent kept min(cache life, 10 min)   │ (stopped: no grace, agent stops at once)
                        │ timer                           │
                        ▼                                 ▼
              ended · phase stopped (session kept on disk)
                        │  tell_thread (done/failed) or a user message → working, phase turn, SAME session
                        │  7 days (KEEP_MS)
                        ▼
                    archived · parked ──threadKeepDays──► deleted
```

## Transitions and who triggers them

| From → to | Trigger | Who |
| --- | --- | --- |
| → `waiting` | `add_task`, `startThread`, a routine run, a bot request | coordinator, user, routine, other bot |
| `waiting` → `working·turn` | dispatcher pass | host |
| `turn` → `background` | turn ends while its work runs (`Actor::left_running`: `Left::Reported` or `Left::Detached`) | thread (fact checked by the host) |
| `background` → `turn` | the work ends: the agent's own turn (`AgentTurn::Own`) or, when no turn follows within a short wait (60 s), the host's report request | thread / host timer |
| `turn` → `awaiting` | a card or `ask_chat` question open at the turn's end, a usage limit, a sign-in | thread / host |
| `awaiting` → `turn` | the answer arrives in the inbox (a press, `answer_thread`, the limit resets) | user / coordinator / host timer |
| `turn` → `settling` | turn ends with nothing running and no report item | thread |
| `settling` → ended | `report_task` (or the fallback report) | thread |
| `settling` → `failed` | no report by the deadline (one request, one turn) | host |
| working, agent left in its shim | host stops for update/reinstall/restart, unless a `Tie` holds it ([below](../thread-lifecycle-and-mailbox.md#idle-stop-detach-and-kill)); phase unchanged | host |
| shim → same phase | next host's `Adoptions::restore` + `work::pick_up` | host |
| shim → agent stopped | no host within the shim's `UNATTENDED` 10 min, or no shim (Windows, `CODYNC_AGENT_SHIMS=off`): resume rules as today | shim / host |
| `awaiting`, agent running → agent stopped | its idle stop (the bot's idle time); task stays `working · awaiting` | host timer |
| working → `stopped` status | `stopWork`, `steer_task stop` | user / coordinator |
| ended → `grace` | the task ends done or failed | host |
| `grace` → `stopped` phase | `min(cache life, 10 min)` | host timer |
| ended → working | `tell_thread` (done/failed), a user message, a late `answer_thread` to a question the report left open | coordinator / user |
| ended → archived | `work::age`, 7 days | host |
| any → stuck alert | the [watchdog](../../features/work.md#watchdog) (looping, failing, quiet, card open 2 h): asks the coordinator, never kills | host timer |

## What is kept at each stage

| Stage | Session | Agent process / shim | Prompt cache | Transcript, mailbox | Worktree | Dev servers |
| --- | --- | --- | --- | --- | --- | --- |
| working (`turn`, `background`, `settling`) | open | running (or in its shim while detached) | warm | kept | kept | kept |
| working · `awaiting` | open, then resumable | running until its idle stop, then none | aging | kept | kept | kept |
| grace | open | running | warm | kept | kept | kept |
| ended · stopped | on disk, resumable | none | cools past its TTL | kept | kept if it had changes | see [dev servers](#dev-servers-when-a-task-ends) |
| archived · parked | on disk | none | cold | kept | as left | stopped |
| deleted | gone | none | none | gone | removed | stopped |

A done or failed thread resumes in the **same session**: `tell_thread` and a user message already reopen it
(`thread::reopen`, `tell::resume`), with `session/load`/`resume` where the agent can and `prompts::picked_up`
otherwise. That stays; what's new is that the reopen is an inbox item with an id, so it survives a host restart.

## Waiting / background: a phase, not a status

Decision: **`background` is a phase of `working`, shown on the wire as `phase: "background"`; no new status.**

- Status answers "whose move is it, and is the task over": `working` (the thread's), `needsYou` (the user's), ended.
  A thread waiting on its own CI, workflow or build is still the thread's move. A new status would need every client,
  the dispatcher's seat count, the sweep and `work_status` to treat it as working anyway.
- Precedent: `needsYou` is already derived at wire time from the runtime (`tasks::asks_user`), and
  `runtime.background` / the wire's `background` list already exist; the clients already draw the background capsule.
- `waiting` is taken: it's a queued task. A second "waiting" would collide on the wire and in the UI copy.
- Additive on the wire: no `minApp` raise, no release gate.

Clients show the phase in the status line: "Working" / "In the background · <name>" / "Waiting for you" /
"Waiting for an answer from the chat" / "Reporting" (settling), from `phase` and `background`.

## Dev servers when a task ends

Today a [dev server](../../features/dev-servers.md) started with `start_dev_server` is the host's child and outlives the
agent; one the agent started itself keeps the agent alive (`background_work`); a server never holds the task
working (`DevServers::agent_serving_commands`; only commands beyond those that left a server listening do, `background_tasks::awaited`).

Proposed: a server records the task that started it (`DevServer.task`). When the task ends, its servers **keep
running** and the report item lists them (name, port, URL) with a Stop action in every client; they stop when the
task's worktree goes (as today), when the thread is archived, when the thread is deleted, or when the user or bot
stops them. A server the agent started itself (unmanaged) keeps the ended thread's agent past its grace, so the
report says so and offers Stop, which stops that agent. Why not stop at task end: the server is often the
deliverable ("run it so I can look"), and the user reads the report minutes later.
