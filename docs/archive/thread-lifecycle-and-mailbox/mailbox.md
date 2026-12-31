---
description: Read when you ask how words between a chat and its threads were to be kept in a mailbox, and which ways of losing them it was to close.
---
# The mailbox between a thread and its chat, as designed

The design of 2026-12-04 as it was written: "today" is that day. What was built of it and what was dropped: [the plan](../thread-lifecycle-and-mailbox.md#parts). Never built as a mailbox: what comes back goes through [conversations](../../features/conversations.md) now.

## Contents

- [Loss paths today](#loss-paths-today)
- [The item](#the-item)
- [Outbox: what a thread says](#outbox-what-a-thread-says)
- [Inbox: what a thread hears](#inbox-what-a-thread-hears)
- [Delivery, ack, order, dedup, retries](#delivery-ack-order-dedup-retries)
- [What clients show](#what-clients-show)
- [Analytics](#analytics)
- [3. Mapping onto the code and migration](#3-mapping-onto-the-code-and-migration)

## Loss paths today

| Path | Where | Closed by |
| --- | --- | --- |
| The report is one turn's `final_text`: its `send_message` texts joined, else its last agent message (a pass excluded), else the files summary; an earlier turn's message of the same round that held the result is never sent | `agent/bot/turn.rs` `final_text`, `work::end` | `report_task` with a self-contained text; fallback report built from the same three sources over the whole round |
| A nudge after the thread already wrote its result: `wait_for` ("if it already finished, end with that report now") and `report_when_idle` ("If it is done, end with your report") start a turn whose last text is "see previous" | `chat/work/prompts.rs` :55, :73; `work::hold`, `ask_idle_report` | the result is already an outbox item; the nudge says it was received and asks only for what's new; `settling` replaces both nudges |
| A turn's `Outcome::Waiting` keeps its last message but sends nothing | `work::finished` | progress messages are outbox items, readable and bundled with the report |
| A question (`tell_thread`'s `reply`) takes the thread's next message as the answer, so a turn whose next message was the report loses it from the report | `chat/work/reply.rs` `heard` / `answered` | the answer is a `tell_chat` item with `replyTo`; the last-message rule is only a fallback |
| Pending questions (`tell_thread`'s `reply`, `ask_chat`) are in memory (`Work.replies`, `Work.questions`) and is lost on restart | `chat/work/mod.rs` | question rows in the mailbox |
| A late `answer_thread` to an ended task is refused (`Ended::Refuse`) | `ask_chat.rs` | the answer is an inbox item; the question shows expired to the chat if the task ended |
| A thread message queued at a host restart is marked `failed` | [talking to a thread](../../features/work.md#talking-to-a-thread) | queued inbox items stay queued and go out when the turn resumes |
| Report text cut at 8000 characters (`MAX_REPORT`), the wire `result` at 280 | `work::report_text`, `tasks::wire` | the cut stays for the prompt, but the item keeps the whole text and the prompt says how to read the rest (`recall_task`) |

`task.report` + `work::reported` + `pick_up` is already a one-slot, at-least-once outbox for the report, and
`clientNonce` already dedups a user's message. The mailbox generalizes those two; it doesn't add a parallel path.

## The item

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

## Outbox: what a thread says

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

## Inbox: what a thread hears

| Kind | From | Mode | Delivered |
| --- | --- | --- | --- |
| `told` | `tell_thread` | `next`, or `now` | queued behind the turn, or steered in (`_session/steering`, else the turn is stopped for it); to a waiting task: read when it starts (replaces `task.relayed`) |
| `asked` | `tell_thread` with `reply` | `next`, or `now` | as `told`, never kept with the task; its answer is an `out·answer` with `reply_to` |
| `answer` | `answer_thread` | `now` if a turn runs, else `wake` | ends the `awaiting` phase |
| `user` | the user in the thread (`send`) | `next` / `now` (Send now) | as today, `clientNonce` → the item's id |
| `host` | the host (report request, wait-for request, picked up, an `ask_chat` question expired) | `next` | each says which outbox item it already has |

A stopped thread (ended, or `awaiting` with its agent stopped) is woken by a `wake` item: its actor starts and opens
the same session, as a reopen does today (`thread::post_to` → `reopen`).

## Delivery, ack, order, dedup, retries

- **To the chat** (out): `queued` items of a bot go out in one coordinator turn (then `HostTurn::TaskReport`, since replaced by the
  conversation's conclusion, [work](../../features/work.md#report), would grow into `HostTurn::Mail`), in `created_at` order, each thread's in `seq`. The prompt names each item's id. `delivered` when
  the turn starts; `done` when it ends normally. A turn that fails, is stopped, or is cut by a restart puts its items
  back to `queued` (`attempts + 1`); after 3 attempts the item is posted in the chat as a notice (today's
  `"<title>" finished in the background: …`) and marked `done` with `shown: notice`. The ack is "the consuming turn
  ended", because a delivery costs a model turn and nothing finer is observable.
- **Progress doesn't wake the chat** by default: it sits in the mailbox (shown in the thread, read by `work_status` /
  `recall_task`), and goes out bundled with the next item that does (a question, an answer, the report).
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

## What clients show

The same everywhere (iOS `ThreadChatView` / `WorkTimeline`, Android `ThreadChat.kt` / `TaskFeed.kt`, desktop
`ThreadChat` / `WorkTimeline` / `WorkRows`, terminal `view/thread.rs` / `view/work.rs`):

- **Thread page**: an outbox item is the thread's message with a small delivery mark (sent to the chat / waiting /
  couldn't be sent, retry); the report is a distinct card ("Report", its outcome, servers left running with Stop);
  an inbox item from the chat is quoted as "from the chat" (today's relay look) with its own mark (queued / heard).
- **Chat**: the coordinator turn that carried items shows them as chips ("Report from <title>", "Question from
  <title>") that open the thread at that item.
- **Status line**: from `phase` ([above](lifecycle.md#waiting--background-a-phase-not-a-status)).
- **Terminal**: the same marks as text (`✓ sent`, `… waiting`, `✗ retry`), `r` retries an item.

Wire (all additive, no `minApp` change): task `phase`, `mail: {queued, lastReport}`; event `{type: "mail", rev, item}`
emitted under `Hub::emit_lock` like `threadEntry`, and a `mail {botId, taskId}` method for the list (as
`threadEntries`).

## Analytics

Per [adding a feature](../../features/analytics.md#adding-a-feature) and [fixing a bug](../../features/analytics.md#fixing-a-bug):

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
`tui/app/work.rs`). Docs updated with each stage: [work](../../features/work.md), [conversation
runtime](../../architecture/conversation-runtime.md), [agent shim](../../architecture/agent-shim.md),
[dev servers](../../features/dev-servers.md), [analytics events](../../reference/analytics-events.md), the user manual's
threads page.
