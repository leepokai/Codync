---
description: Read when you ask why a thread has phases, why a report is asked for at once, or why there is no mailbox between a thread and its chat.
status: built
updated: 2026-12-28
---

# Thread lifecycle and mailbox

**Now:** [phases and whose move it is](../features/work.md#phases-and-whose-move-it-is); what a thread and its chat say to each other: [conversations](../features/conversations.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What was built](#what-was-built)
- [Why](#why)
- [Idle stop, detach and kill](#idle-stop-detach-and-kill)
- [Routine runs and other bots' requests](#routine-runs-and-other-bots-requests)

## Goal

No task stays working with nothing behind it, and nothing a thread says to its chat gets lost. Reached when a working task always has a way out that the host owns, and when a report, a question or an answer reaches whom it is for, also over a host restart.

## Decided

- 2026-12-04: What a thread's worker does (its phase) is kept apart from its task's status, and a working task always has a phase the host can end. Why: every incident of [2026-12-03](#why) sat where the task said `working` and nothing said what its agent was doing.
- 2026-12-04: Background work is a phase of `working`, not a status of its own. Why: it is still the thread's move, and a new status would need every client, the seats, the sweep and `work_status` to treat it as working anyway ([in full](thread-lifecycle-and-mailbox/lifecycle.md#waiting--background-a-phase-not-a-status)).
- 2026-12-04: The queued status keeps its name `waiting` on the wire, though it reads like waiting for background work. Why: a rename raises `minApp` and holds the release for the stores, and the phase says what the name doesn't.
- 2026-12-04: Dev servers go on when their task ends. Why: the server is often what was asked for, and the user reads the report minutes later ([today's rules](../features/dev-servers.md#why-the-host-runs-them)).
- 2026-12-05: Only `settling` is saved; every other phase is read from the thread's runtime each time. It replaces saving the phase on the task. Why: the host holds a deadline on `settling` over a restart; the rest can be derived, as `needsYou` already was.
- 2026-12-05: A thread with nothing running and no report is asked for it once, right then, and its task fails after 15 minutes without one. Why: it gets there only when its round said nothing that can be reported, so a second request rarely gets more.
- 2026-12-05: Reported background work has no time limit, only the watchdog; what runs detached counts for 4 hours at most. Why: a CI run can take an hour, and a watcher never ends.
- 2026-12-05: A short report the host asked for starts with the longer progress message before it. Why: the chat reads only the report and would get "see above".
- 2026-12-06: `ask_chat` returns at once and the answer comes as a message. Since 2026-12-25 it is a thread's question to its own bot, on the page of the two. Why: the thread goes on with what doesn't depend on the answer, instead of a call held for 270 seconds.
- 2026-12-10: Another bot's request is no task any more; the two bots' conversation answers it. It replaces what is said of requests [below](#routine-runs-and-other-bots-requests). Why: the user can open such a conversation and join it (#880).
- 2026-12-18: A thread's report goes through its conversation with its bot, and stays kept until a turn has read it. It takes the place of the outbox. Why: every exchange between two sessions then comes back one way ([what comes back](../features/conversations/why-what-comes-back.md)).

## Parts

| Part | State | Pull request |
|---|---|---|
| Phases, whose move it is, and the report asked for at once | built | `f24c5d7ca3` |
| `ask_chat` past its call | built | `149c53b995`; since #1646 a question like any other |
| Outbox: a `mail` table, `report_task`, `tell_chat`. Reports go through conversations instead | dropped | #1326 |
| Inbox as rows of that table. A user's queued message (#956), a question and a late answer (#1646) outlive a restart where they stand | dropped | |
| Grace after a task ended, and the `stopped` and `parked` phases. Never taken up; the grace stands in [idle stop and the prompt cache](../plans/idle-and-prompt-cache.md#recommendation), which proposed it first | dropped | |
| Servers named in the report with a Stop, and stopped as the thread is archived. Never taken up; a bot's Details lists its servers with their Stop | dropped | |
| Delivery marks, a report card and chips in the clients, which showed the mailbox | dropped | |

## Open decisions

None.

## Not doing

- A tool for the report (`report_task`), refused when it only points elsewhere: the thread's last message stays its report, and the host joins the longer message before a short one it asked for.
- A hard limit on background work that then fails the task: the watchdog asks the coordinator instead.
- A mailbox beside conversations: it would be a second way for the same words to come back.

## What was built

The source of truth is [work: phases](../features/work.md#phases-and-whose-move-it-is). It differs from [the design](thread-lifecycle-and-mailbox/lifecycle.md) so:

- `chat/work/phase.rs`: `Phase` = `turn` | `background` | `awaiting(user | chat | bot | resend)` | `settling`, with `Next`
  (whose move). Only `settling` is saved (`Task::settling`); the rest is derived from the thread's runtime each time
  it is read, as `needsYou` already was. `awaiting(chat)` lasts while an `ask_chat` question is open, past the thread's turn
  (`ask_chat` and `request_decision` return at once; a thread whose turn ends with one open waits for its answer,
  `Held::Question` / `Held::Choice`). Questions outlive a host restart since 2.66.0
  ([questions](../features/conversations/questions.md)).
- Settling is entered without the mailbox: a turn that ends with nothing to report, background work that ended with
  no turn of the agent's own within a minute (or was stopped), detached work that ended, or the idle stop finding no
  phase. One request (`prompts::settle`), a 15-minute deadline while no turn runs (the watchdog, for every source),
  then `failed` (`NoReport`). It applies to every source but routine runs.
- `work::hold`, `Task::held`, `ask_idle_report` and the three nudges are gone; detached work is a `background` entry
  the actor polls, so a turn that leaves it no longer fails the task. `Failure::Background` stays only so boxes that
  hold it still read.
- "See above" reports: until the outbox, a short report the host asked for (settling) after a longer progress message
  of the round starts with it (`Task::progress`).
- The watchdog never flags `background` or `awaiting` (it never did, since it looked at running turns only).

The design in full: [the lifecycle](thread-lifecycle-and-mailbox/lifecycle.md) (phases, transitions, what is kept at each stage, dev servers) and [the mailbox](thread-lifecycle-and-mailbox/mailbox.md) (loss paths, items, delivery, analytics, the stages).

## Why

A thread has two lives that today's code keeps in one place: the **task's** (queued, working, ended: saved in the box,
`tasks::Status`) and the **agent's** (a turn runs, it rests, background work runs, it sits in a shim, it was stopped:
in memory, `hub::Runtime`, `Actor`, `shim::Kept`). Every incident below sat in a cell where the task said `working`
and nothing modeled what the agent was doing:

| Incident (2026-12-03) | Cell | Patch today |
| --- | --- | --- |
| A thread whose workflow ended was idle-stopped a moment before Claude's own turn would report | working · agent at rest, counted from a turn hours old | `idle_from_now` restarts the clock when reported work ends; `ask_idle_report` at the stop (b69574c4a) |
| On host reinstall a thread running a command beside a dev server was killed, not left to its shim | working · background (a command `waits_on_background` didn't count) | `leave_idle` keeps any idle agent whose task works; `Tie` reasons logged |
| "its agent stopped without finishing" | working · no agent, no turn | the hourly sweep (`sweep::LOST`): back to waiting once, then failed |
| A report said "the previous message is the result" and the bot never got that message | report = last message only | none |

The fix is to model both axes and to make what a thread says a durable item with a delivery state, instead of
"whatever the turn's last message was".

## Idle stop, detach and kill

As designed on 2026-12-04, with the grace that was never built. What ties an agent to its host today: [agents that outlive a host restart](../architecture/agent-shim.md#leaving-an-agent-and-taking-it-over).

| | Idle stop | Detach | Kill |
| --- | --- | --- | --- |
| When | in `grace` (task ended), and in `awaiting` at the bot's idle time | the host stops while the thread is working and no `Tie` holds it | the task is stopped; `grace` ran out; the agent is restarted for a model or fallback change; the thread is deleted |
| Agent | stops; session resumable | keeps running in its shim | stops |
| Its process tree | goes with it (`end_groups`) | keeps running | goes with it |
| Background work | none can run (it would be `background`, not `grace`) | keeps running | lost: `background_lost` |

So **a working thread is idle-stopped only while `awaiting`** (the answer may be hours away; the session resumes
when it comes): the 30-minute `IdleTimer::Fixed` for threads stays for that phase only. In every other working phase
a thread leaves only by its own exit ([transitions](thread-lifecycle-and-mailbox/lifecycle.md#transitions-and-who-triggers-them)), and the watchdog catches one that hangs. Otherwise the idle stop exists
only after the task ended, as the grace of [idle and the prompt cache](../plans/idle-and-prompt-cache.md#recommendation) recommendation 3
(`min(cache_life, 10 minutes)`), which this plan builds.

Detach is the default for every working thread; `leave_running` refuses only for a `shim::Tie`, a state the next host
can't take over:

| `Tie` | Today | With this plan |
| --- | --- | --- |
| `Grants` | a cloud computer's keeper grants (`conn.acp.holds()`) end with the host | stays |
| `Card` | a card or question waiting on the user (`perms` / `asked`) | stays for a permission card; an `ask_chat` question no longer ties (it is a mailbox row, its answer an inbox item) |
| `Request`, `NotResumable` | a turn for another bot, a group, a routine or a workflow, which the next host wouldn't resume | stays |
| `AgentTurn` | a turn the agent began by itself, which no prompt answer ends | stays |
| `Compaction`, `Steer`, `Cancel`, `Restart`, `Opening`, `NoSession`, `Detach` | a compaction, steer, stop, switch or session opening mid-flight, or the shim refusing | stays |
| `NoTask` | a thread whose task ended (`grace`): the next host takes up no thread without one | stays: `grace` isn't detached, its agent stops with the host and the ended thread resumes on its next message |

What a host stop does per phase: `turn`, `background`, `settling` and `awaiting` (agent running) are left to the
shim unless a tie above holds; a tied working thread's agent stops with the host and its task takes today's restart
cut-off (the bot's own work back to `waiting` once, then `failed` `restart`; a routine run or a request fails at
once); `awaiting` with its agent already stopped, ended, and parked threads have no agent to leave.

## Routine runs and other bots' requests

As designed on 2026-12-04; of it, no grace and `no_report` as a failure hold.

They are tasks too ([`sources`](../features/work.md)), but their result isn't a coordinator turn:

- **Where the report goes**: as today, a routine run's report is posted to the chat as the routine's message and a
  request's goes to the asking bot as its reply, whole (`report_text` cuts only own work to `MAX_REPORT`); only own
  work's `out·report` items go out in `HostTurn::Mail`.
- **`(pass)`**: a routine run whose fallback is empty or a pass ends `done` with an empty result, as today; it never
  enters `settling`.
- **No grace**: a routine run's agent keeps stopping at done (`release_spent` → `Retired::RoutineFinished`), and a
  request's thread ends as today; `grace` is for own work.
- **`NoReport`**: today own work that ends with nothing to report is `done` with `Failure::NoReport`; here it is
  `failed` after `settling` (a change to `work_finished`'s `no_report`, which [analytics](thread-lifecycle-and-mailbox/mailbox.md#analytics) notes).
