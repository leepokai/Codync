# Thread lifecycle and mailbox

> Superseded in part (2.61.0): another bot's `message_bot` request is no longer a task or an exchange notice; it is
> answered in [the two bots' conversation](../features/bot-collaboration.md#how-a-message-runs).

**Status: phases and settling Built** (2026-12-05); the mailbox (§2), `grace`, `stopped`/`parked` phases and the
dev server changes are still proposed. The owner asked for a design of a thread's lifecycle and of its inbox and
outbox ("要設計一下 thread 的生命週期和 thread 的 inbox outbox"). Decisions waiting for the owner are under
[open questions](#open-questions).

**What was built** (the source of truth is now [work: phases](../features/work.md#phases-and-whose-move-it-is)), and how it
differs from §1 below, which stays as the design for the rest:

- `chat/work/phase.rs`: `Phase` = `turn` | `background` | `awaiting(user | chat | thread | bot | resend)` | `settling`, with `Next`
  (whose move). Only `settling` is saved (`Task::settling`); the rest is derived from the thread's runtime each time
  it is read, as `needsYou` already was. `awaiting(chat)` lasts while an `ask_chat` question is open, past the thread's turn
  (`ask_chat` and `request_decision` return at once; a thread whose turn ends with one open waits for its answer,
  `Held::Question` / `Held::Choice`). Built; questions surviving a host restart are part of the mailbox.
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

Sources of truth this builds on (read them first; this page only says what changes):
[work: tasks and threads](../features/work.md), [bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work),
[event box](event-box.md), [idle stop and the prompt cache](idle-and-prompt-cache.md),
[agents that outlive a host restart](../architecture/agent-shim.md), [dev servers](../features/dev-servers.md),
[Claude Code: background work](../upstream-agents/claude-code.md#background-work),
[analytics events](../reference/analytics-events.md).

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

## Words

- **Task status**: the box's, saved, on the wire (`waiting` / `working` / `needsYou` / `done` / `failed` /
  `stopped`). Unchanged by this plan except where named.
- **Phase**: what the thread's worker is doing for a working or ended task (below). Saved on the task, so a host
  restart and the sweep read it instead of guessing.
- **Mailbox**: the thread's **inbox** (what the chat, the user and the host send it) and **outbox** (what it sends
  the chat). One row per item in a new `mail` table, pointing at the transcript entry it is (no second copy of the
  text, as [talking to a thread](../features/work.md#talking-to-a-thread) requires), with a delivery state.

## 1. Lifecycle

### The two axes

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
phase, and the next host adopts the agent into it (see [detach](#idle-stop-detach-and-kill)).

Legal cells (anything else is a bug the host logs and fixes on the spot, `thread_phase_invalid`):

| Task status | Phases |
| --- | --- |
| `waiting` | none (no thread yet), or `stopped` for a task set aside or cut in on |
| `working` | `turn`, `background`, `awaiting`, `settling` |
| `needsYou` (derived) | `awaiting` with an open card |
| `done` / `failed` / `stopped` | `grace`, `stopped`, `parked` |

The rule that removes the "lost" class of bugs: **a working task always has a phase with a way out that the host
owns** (a timer, an inbox item, a deadline). The one exception is `background`, which ends when its work does and
has only the watchdog behind it ([open question 7](#open-questions)). "Working, agent at rest, nothing runs" isn't a
resting place: it is `settling`, entered the moment the turn ends, and the host asks for the report once, right then,
not 30 minutes later.
The hourly sweep stays, but only as an invariant check: a working task it finds with no live phase is a bug report
(`work_finished error: lost` plus `thread_phase_invalid`), not a normal path.

### State diagram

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

### Transitions and who triggers them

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
| working, agent left in its shim | host stops for update/reinstall/restart, unless a `Tie` holds it ([below](#idle-stop-detach-and-kill)); phase unchanged | host |
| shim → same phase | next host's `Adoptions::restore` + `work::pick_up` | host |
| shim → agent stopped | no host within the shim's `UNATTENDED` 10 min, or no shim (Windows, `CODYNC_AGENT_SHIMS=off`): resume rules as today | shim / host |
| `awaiting`, agent running → agent stopped | its idle stop (the bot's idle time); task stays `working · awaiting` | host timer |
| working → `stopped` status | `stopWork`, `steer_task stop` | user / coordinator |
| ended → `grace` | the task ends done or failed | host |
| `grace` → `stopped` phase | `min(cache life, 10 min)` | host timer |
| ended → working | `tell_thread` (done/failed), a user message, a late `answer_thread` to a question the report left open | coordinator / user |
| ended → archived | `work::age`, 7 days | host |
| any → stuck alert | the [watchdog](../features/work.md#watchdog) (looping, failing, quiet, card open 2 h): asks the coordinator, never kills | host timer |

### What is kept at each stage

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

### Idle stop, detach and kill

| | Idle stop | Detach | Kill |
| --- | --- | --- | --- |
| When | in `grace` (task ended), and in `awaiting` at the bot's idle time | the host stops while the thread is working and no `Tie` holds it | the task is stopped; `grace` ran out; the agent is restarted for a model or fallback change; the thread is deleted |
| Agent | stops; session resumable | keeps running in its shim | stops |
| Its process tree | goes with it (`end_groups`) | keeps running | goes with it |
| Background work | none can run (it would be `background`, not `grace`) | keeps running | lost: `background_lost` |

So **a working thread is idle-stopped only while `awaiting`** (the answer may be hours away; the session resumes
when it comes): the 30-minute `IdleTimer::Fixed` for threads stays for that phase only. In every other working phase
a thread leaves only by its own exit (above), and the watchdog catches one that hangs. Otherwise the idle stop exists
only after the task ended, as the grace of [idle and the prompt cache](idle-and-prompt-cache.md#recommendation) recommendation 3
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

### Waiting / background: a phase, not a status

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

### Dev servers when a task ends

Today a [dev server](../features/dev-servers.md) started with `start_dev_server` is the host's child and outlives the
agent; one the agent started itself keeps the agent alive (`background_work`); a server never holds the task
working (`DevServers::agent_serving_commands`; only commands beyond those that left a server listening do, `background_tasks::awaited`).

Proposed: a server records the task that started it (`DevServer.task`). When the task ends, its servers **keep
running** and the report item lists them (name, port, URL) with a Stop action in every client; they stop when the
task's worktree goes (as today), when the thread is archived, when the thread is deleted, or when the user or bot
stops them. A server the agent started itself (unmanaged) keeps the ended thread's agent past its grace, so the
report says so and offers Stop, which stops that agent. Why not stop at task end: the server is often the
deliverable ("run it so I can look"), and the user reads the report minutes later. See open question 2.

## 2. Mailbox

### Loss paths today

| Path | Where | Closed by |
| --- | --- | --- |
| The report is one turn's `final_text`: its `send_message` texts joined, else its last agent message (a pass excluded), else the files summary; an earlier turn's message of the same round that held the result is never sent | `agent/bot/turn.rs` `final_text`, `work::end` | `report_task` with a self-contained text; fallback report built from the same three sources over the whole round |
| A nudge after the thread already wrote its result: `wait_for` ("if it already finished, end with that report now") and `report_when_idle` ("If it is done, end with your report") start a turn whose last text is "see previous" | `chat/work/prompts.rs` :55, :73; `work::hold`, `ask_idle_report` | the result is already an outbox item; the nudge says it was received and asks only for what's new; `settling` replaces both nudges |
| A turn's `Outcome::Waiting` keeps its last message but sends nothing | `work::finished` | progress messages are outbox items, readable and bundled with the report |
| A question (`tell_thread`'s `reply`) takes the thread's next message as the answer, so a turn whose next message was the report loses it from the report | `chat/work/reply.rs` `heard` / `answered` | the answer is a `tell_chat` item with `replyTo`; the last-message rule is only a fallback |
| Pending questions (`tell_thread`'s `reply`, `ask_chat`) are in memory (`Work.replies`, `Work.questions`) and is lost on restart | `chat/work/mod.rs` | question rows in the mailbox |
| A late `answer_thread` to an ended task is refused (`Ended::Refuse`) | `ask_chat.rs` | the answer is an inbox item; the question shows expired to the chat if the task ended |
| A thread message queued at a host restart is marked `failed` | [talking to a thread](../features/work.md#talking-to-a-thread) | queued inbox items stay queued and go out when the turn resumes |
| Report text cut at 8000 characters (`MAX_REPORT`), the wire `result` at 280 | `work::report_text`, `tasks::wire` | the cut stays for the prompt, but the item keeps the whole text and the prompt says how to read the rest (`recall_task`) |

`task.report` + `work::reported` + `pick_up` is already a one-slot, at-least-once outbox for the report, and
`clientNonce` already dedups a user's message. The mailbox generalizes those two; it doesn't add a parallel path.

### The item

Table `mail` in `codync.db` (beside `entries`):

| Column | Meaning |
| --- | --- |
| `id` | `m-<uuid>`, also in the prompt that carries it (`[mail m-…]`) |
| `bot`, `thread`, `task` | owner bot, thread bot, task |
| `dir` | `in` (to the thread) / `out` (to the chat) |
| `seq` | per thread and direction, from 1, no gaps: the order items are delivered in |
| `kind` | in: `told` (tell_thread), `asked` (tell_thread with `reply`), `answer` (answer_thread), `user` (a message in the thread), `host` (a host request: report, wait). out: `progress`, `question` (ask_chat), `answer` (to an `asked`), `report` |
| `entry` | the transcript entry that is the text (the thread's or the chat's); `report` keeps its whole text in `body` since it's a tool call's argument |
| `reply_to` | the item it answers |
| `mode` | in only: `now` (steer into the running turn), `next` (behind it), `wake` (start the stopped agent) |
| `state` | `queued` → `delivered` (in a prompt that reached the agent) → `done` (that turn ended normally); or `expired` / `dropped` (with a reason) |
| `attempts`, `created_at`, `updated_at` | retries and timing |

Every write will happen under the box's lock (`tasks::change`) in the same SQLite transaction as the task change it
goes with, so a report and the task's end are never saved apart. Today `tasks::change` reads the box's JSON from `kv`
and writes it back with one `kv_set`, with no transaction across tables; stage 1 makes it one.

### Outbox: what a thread says

Two tools on a worker's `chat` server, the mirror of the coordinator's:

- **`tell_chat {text, replyTo?}`**: progress, or the answer to the bot's question (`tell_thread`'s `reply`; `replyTo`). Doesn't end anything.
- **`report_task {text, outcome: done | failed}`**: the final report, **self-contained**: the tool's description says
  the coordinator sees only this text, so it repeats what it found, and the host refuses a text that is empty or only
  points elsewhere (shorter than 200 characters while undelivered `progress` of the round is longer; the refusal says
  to include it). Once called, the task ends with that item when the turn ends; later text in the turn doesn't
  replace it. A second call replaces the first while the turn runs.
- **`ask_chat`** stays as is, its question is an `out·question` item.

Fallback, for an agent that ends its turn without `report_task` (every ACP backend gets the tools, but a model may not
use them): the report is the round's undelivered `send_message` texts and agent messages in order (passes excluded,
not only the last turn's), else the files summary, as `final_text` picks today; cut from the oldest first to
`MAX_REPORT` (own work only), and `report_fallback` is sent with why. Only a turn with no report, no such message and
no files summary enters `settling`.

### Routine runs and other bots' requests

They are tasks too ([`sources`](../features/work.md)), but their result isn't a coordinator turn:

- **Where the report goes**: as today, a routine run's report is posted to the chat as the routine's message and a
  request's goes to the asking bot as its reply, whole (`report_text` cuts only own work to `MAX_REPORT`); only own
  work's `out·report` items go out in `HostTurn::Mail`.
- **`(pass)`**: a routine run whose fallback is empty or a pass ends `done` with an empty result, as today; it never
  enters `settling`.
- **No grace**: a routine run's agent keeps stopping at done (`release_spent` → `Retired::RoutineFinished`), and a
  request's thread ends as today; `grace` is for own work.
- **`NoReport`**: today own work that ends with nothing to report is `done` with `Failure::NoReport`; here it is
  `failed` after `settling` (a change to `work_finished`'s `no_report`, which [analytics](#analytics) notes).

### Inbox: what a thread hears

| Kind | From | Mode | Delivered |
| --- | --- | --- | --- |
| `told` | `tell_thread` | `next`, or `now` | queued behind the turn, or steered in (`_session/steering`, else the turn is stopped for it); to a waiting task: read when it starts (replaces `task.relayed`) |
| `asked` | `tell_thread` with `reply` | `next`, or `now` | as `told`, never kept with the task; its answer is an `out·answer` with `reply_to` |
| `answer` | `answer_thread` | `now` if a turn runs, else `wake` | ends the `awaiting` phase |
| `user` | the user in the thread (`send`) | `next` / `now` (Send now) | as today, `clientNonce` → the item's id |
| `host` | the host (report request, wait-for request, picked up, an `ask_chat` question expired) | `next` | each says which outbox item it already has |

A stopped thread (ended, or `awaiting` with its agent stopped) is woken by a `wake` item: its actor starts and opens
the same session, as a reopen does today (`thread::post_to` → `reopen`).

### Delivery, ack, order, dedup, retries

- **To the chat** (out): `queued` items of a bot go out in one coordinator turn (then `HostTurn::TaskReport`, since replaced by the
  conversation's conclusion, [work](../features/work.md#report), would grow into `HostTurn::Mail`), in `created_at` order, each thread's in `seq`. The prompt names each item's id. `delivered` when
  the turn starts; `done` when it ends normally. A turn that fails, is stopped, or is cut by a restart puts its items
  back to `queued` (`attempts + 1`); after 3 attempts the item is posted in the chat as a notice (today's
  `"<title>" finished in the background: …`) and marked `done` with `shown: notice`. The ack is "the consuming turn
  ended", because a delivery costs a model turn and nothing finer is observable.
- **Progress doesn't wake the chat** by default: it sits in the mailbox (shown in the thread, read by `work_status` /
  `recall_task`), and goes out bundled with the next item that does (a question, an answer, the report). See open
  question 4.
- **To the thread** (in): `queued` → `delivered` when the turn that carries it begins (or a steer joins it) →
  `done` when that turn ends. A turn cut by a restart: delivered-but-not-done items are queued again for the resumed
  turn, unless the adopted agent already had them (the shim kept the turn, so the agent heard them).
- **Dedup**: by `id`. A coordinator turn that sees an id it already handled (in its own transcript) skips it: the
  prompt says so. `clientNonce` and `tell_thread`'s own retry carry the id they first got.
- **Order**: per thread and direction by `seq`; no item is delivered before an earlier `queued` one of the same thread
  and direction, except `now` items, which jump the queue (as Send now does).
- **Host restart**: nothing is in memory only. `work::pick_up` becomes "send every `queued` out item, requeue every
  `delivered` one whose turn didn't end". An open `ask_chat` question (in memory today) becomes a question row: the
  answer arrives as an inbox item and the thread is told what it answers.

### `ask_chat` past its call (Built)

The call returns at once (as `request_decision` does): "your chat has your question; its answer comes as a
message". The thread goes on or ends its turn: then the task is `working · awaiting(chat)` (not `settling`), and the
answer, passed on as `tell_thread`'s `now`, wakes it. What is left for the mailbox: the question kept across a host
restart.

### What clients show

The same everywhere (iOS `ThreadChatView` / `WorkTimeline`, Android `ThreadChat.kt` / `TaskFeed.kt`, desktop
`ThreadChat` / `WorkTimeline` / `WorkRows`, terminal `view/thread.rs` / `view/work.rs`):

- **Thread page**: an outbox item is the thread's message with a small delivery mark (sent to the chat / waiting /
  couldn't be sent, retry); the report is a distinct card ("Report", its outcome, servers left running with Stop);
  an inbox item from the chat is quoted as "from the chat" (today's relay look) with its own mark (queued / heard).
- **Chat**: the coordinator turn that carried items shows them as chips ("Report from <title>", "Question from
  <title>") that open the thread at that item.
- **Status line**: from `phase` ([above](#waiting--background-a-phase-not-a-status)).
- **Terminal**: the same marks as text (`✓ sent`, `… waiting`, `✗ retry`), `r` retries an item.

Wire (all additive, no `minApp` change): task `phase`, `mail: {queued, lastReport}`; event `{type: "mail", rev, item}`
emitted under `Hub::emit_lock` like `threadEntry`, and a `mail {botId, taskId}` method for the list (as
`threadEntries`).

### Analytics

Per [adding a feature](../features/analytics.md#adding-a-feature) and [fixing a bug](../features/analytics.md#fixing-a-bug):

| Event | Properties |
| --- | --- |
| `mail_sent` | `dir`, `kind`, `mode`, `agent` |
| `mail_delivered` | `dir`, `kind`, `attempts`, `waitedMs` |
| `mail_failed` | `dir`, `kind`, `reason`: `turn_failed` \| `restart` \| `expired` \| `refused` \| `notice` |
| `report_fallback` | `why`: `no_tool` \| `refused_pointer` \| `empty`, `agent` |
| `thread_phase` | `from`, `to`, `by`: `thread` \| `host` \| `timer` \| `user` \| `chat`, `minutes` |
| `thread_phase_invalid` | `status`, `phase`, `found_by`: `sweep` \| `restart` |

Events this replaces or changes:

| Event | Becomes |
| --- | --- |
| `thread_idle_report` (failure event of the 2026-12-03 idle stops) | `thread_phase` with `to: settling`; its *Bug fixes* insight moves to that, plus `thread_phase_invalid` |
| `work_held` | removed with `work::hold`; `thread_phase` with `to: background` counts the same case |
| `work_finished` `held`, and `error: background` | removed with `work::hold` (a thread left in `background` isn't asked to wait) |
| `work_finished` `error: no_report` | now with `outcome: failed` instead of `done` |

Bug fixes dashboard insights: `report_fallback` by `why` (the "see previous" reports), `mail_failed` by `reason`,
`work_finished` with `error: lost` (should drop to zero) and `thread_phase_invalid`.

## 3. Mapping onto the code and migration

No compatibility layer: each stage deletes what it replaces, and saved data is converted once at host start.

| Stage | Builds | Deletes / replaces | Data conversion |
| --- | --- | --- | --- |
| 1. Outbox and report | `mail` table (`host/src/store/mail.rs`), `tasks::change` made one SQLite transaction writing the box's kv and its `mail` rows (today it is a kv read and `kv_set` under the box's lock), `report_task`, `tell_chat`, fallback report, `HostTurn::Mail`, delivery/retry | `Task.report`, `work::reported`, the report half of `pick_up`, `ask::heard`/`answered` as the answer path, `last_text` as the only report | a saved `task.report` becomes one `out·report` row |
| 2. Inbox | inbox kinds, `wake`, restart keeps queued items, durable questions | `Task.relayed`, `Task.told`, `Task.said` (derived from rows), `Work.asks`, `Work.questions`, `Ended::Refuse` for late answers | `relayed` / `told` become `in·told` / `in·user` rows |
| 3. Phases | `Task.phase`, `settling`, `grace` (`min(cache_life, 10 min)`, own work only), detach for every working thread | `Task.held` and `work::hold`, `ask_idle_report`, `idle_from_now`'s thread case, `IdleTimer::Fixed` for threads outside `awaiting`, the sweep's back-to-waiting-once rule (kept for restart cut-off only), `Failure::Lost` as a normal path; `NoReport` changes from `done` to `failed` (own work only) | working tasks get a phase from their runtime at first start |
| 4. Dev servers | `DevServer.task` (also in `Saved`, so a server started again after a host restart keeps its task), report lists them, stop at archive | | `Saved.task` is optional: an existing record reads as none, and a server with no task keeps today's rules (stops with its worktree or by hand) |
| 5. Clients and site | phase line, delivery marks, report card, chat chips, on iOS, Android, desktop, terminal; `web/` pictures of the thread page | | |

Files that change most: `host/src/chat/work/{mod,tasks,tell,ask,ask_chat,sweep,prompts,tools}.rs`,
`host/src/agent/bot/{lifecycle,turn,background_work,background_tasks,adopt}.rs`, `host/src/agent/shim/kept.rs`,
`host/src/dev_servers/`; then the clients' work models (`WorkTask.swift`, `Work.kt`, `shared/work.ts`,
`tui/app/work.rs`). Docs updated with each stage: [work](../features/work.md), [conversation
runtime](../architecture/conversation-runtime.md), [agent shim](../architecture/agent-shim.md),
[dev servers](../features/dev-servers.md), [analytics events](../reference/analytics-events.md), the user manual's
threads page.

## Open questions

1. **`waiting` → `queued`?** The queued status is named `waiting` on the wire, which reads like Kevin's "waiting for
   background work". (a) keep `waiting`, add `phase` (no gate); (b) rename to `queued` in the same release, raising
   `minApp` and holding the release for the stores. *Recommended: (a) now, (b) with the next release that raises
   `minApp` anyway.*
2. **Dev servers when a task ends.** (a) keep them, list them in the report with Stop, stop at archive or worktree
   removal; (b) stop them at task end unless the report asks to keep them; (c) stop at task end always. *Recommended:
   (a).*
3. **Report tool or last message.** (a) `report_task` required, fallback = every undelivered message of the round;
   (b) keep last-message only, fix the nudges; (c) `report_task` required, a turn without it always enters
   `settling`. *Recommended: (a).*
4. **Does progress wake the coordinator?** (a) never, bundled with the next item; (b) always (a turn per update);
   (c) only when the thread marks it `notify`. *Recommended: (a); (c) if users ask to hear milestones.*
5. **Grace after done.** (a) `min(cache life, 10 min)` as recommended in the idle plan; (b) none (stop at done);
   (c) the bot's own idle rule. *Recommended: (a), and measure follow-up timing (`thread_phase` grace → turn) to
   tune it ([idle plan open question 4](idle-and-prompt-cache.md#open-questions)).*
6. **`settling` deadline.** How long a thread gets to report after the host's one request: (a) one turn, then
   `failed` (`NoReport`) with whatever that turn said as its result; (b) two requests. *Recommended: (a): a thread
   enters `settling` only when its round said nothing reportable, so a second request rarely gets more.*
7. **Background work with no end in sight.** A `background` phase has no timer; a CI wait can take an hour. (a) only
   the watchdog (quiet 60 min asks the coordinator); (b) a hard cap (e.g. 6 h) then `failed`. *Recommended: (a).*
