---
description: Read when you ask how the event box was first designed, with its tasks, the dispatcher, steering, the bot's first tools, the API and the restart rules.
---
# The event box: the first design

Part of [the event box](../event-box.md). As planned and built in November 2026; what runs now is in [work](../../features/work.md).

## Contents

- [Words](#words)
- [A task](#a-task)
- [What goes in](#what-goes-in)
- [The dispatcher](#the-dispatcher)
- [Steering](#steering)
- [Tools (on the `chat` MCP server, replacing the task tools)](#tools-on-the-chat-mcp-server-replacing-the-task-tools)
- [API (clients)](#api-clients)
- [Wire](#wire)
- [Restart, failure, limits](#restart-failure-limits)
- [Analytics](#analytics)

## Words

- **Chat** and **coordinator**: the bot's main conversation, and the agent working in it. The coordinator talks to
  the user, decides what is worth a task, and tells the user what came of it.
- **Task**: one piece of work in the box: a title, a brief, the user's own words, a status.
- **Thread** and **worker**: the conversation where a task is worked away from the chat, one at a time, and the agent
  working in it, with a session of its own: a thread bot ([work](../../features/work.md)). A task names the thread that
  has it.
- **Box**: the bot's tasks. It is the source of truth: a thread that dies leaves its task there.

## A task

| Status | Meaning |
| --- | --- |
| `waiting` | In the box; no thread works on it |
| `working` | A thread works on it |
| `needsYou` | Its thread waits on an approval |
| `done` | Finished; `result` is what its worker reported |
| `failed` | It could not be finished; `result` says why |
| `stopped` | The user or the coordinator stopped it |

These six are the only words for work anywhere: the wire, every client, the bot's tools.

Record (kv `work.<bot>`, one JSON list per bot, replacing `task.<id>`): `id, title, brief, words, notes (what the
user said about it since, with their words), status, order, after (a task it should follow in the same session),
thread (the thread bot that has or had it), cutIn (it gave way once), hops, createdAt, startedAt, endedAt, result,
report (until the coordinator's turn for it has ended)`.

## What goes in

**Decided.** The user talks to the coordinator; when it judges the request worth it, it adds a task. Short things it
answers itself. A run of one of the bot's routines and another bot's request are tasks too (stage 3): the host adds
them, and their result goes to the chat as the routine's message or back to the asking bot, not through the
coordinator.

## The dispatcher

**Decided.** The user sets one number per bot, **threads at once** (`maxThreads`, 1 to 99, or Unlimited (`null`, the default) where `hello.unlimitedThreads`; Unlimited / Specific number in **Limits**).
*(Decided 2026-11-15)* There is no limit for the computer as a whole: each bot's own number is the only ceiling. Within it the dispatcher decides how many run: the number is a ceiling, not a target.

One function, `work::dispatch(hub, bot)`, run whenever the bot's box or one of its threads changes (a task added,
moved, dropped or retried; a worker's turn over; the coordinator's turn over; the setting changed; host start). For
each waiting task, lowest `order` first:

1. **It follows a task** (`after`) whose thread is alive and idle (its last task ended): that thread takes it, in the
   same session. If that thread is working, the task waits for it. If that thread is gone, the task is an ordinary one.
2. **Otherwise a new thread starts for it** when the bot is under `maxThreads` and the agent is
   not near its usage limit (near it, on a bot with Slow down near usage limit on, which is off unless turned on, only
   when none of the bot's threads runs).
3. **Otherwise it waits.** Nothing is refused for being over the ceiling.

A task added during the coordinator's turn starts when that turn ends (a fork taken mid-turn would carry an
unanswered tool call), as tasks do today. A thread with no task left ends: its session is closed and its process
stopped; its transcript stays for its tasks' details. The dispatcher never starts a thread only because the bot is under its number.

Why a task waits is on the wire (`wait`): `next` (it starts when a thread is free), `behind` with how many are
ahead, `after` (it follows a working task), `usage`.

## Steering

**Decided.** Three places to cut in; the box's own is only about order.

| Where | What it does |
| --- | --- |
| The chat with the coordinator | As today: a message sent while it answers waits above the composer, and can be sent now or removed. |
| The box | **First**: a waiting task moves to the front. Order only. |
| A running thread | The user writes to the thread of the bot's own task as to a chat (stage 11; before it, a thread's session was never written into). To put a task on a busy bot **now**, a thread gives way: its work is closed and a new session starts for the task. |

**Cutting in** (`now`), when every thread is busy: the user picks which working task gives way (or the coordinator
names it; with none named, the one that started last). That thread is stopped and deleted, its task returns to the
front of the box with `cutIn` set, and starts again later in a new session from its brief and notes. A new thread
starts the task that cut in. With a thread free, `now` is just `first`; so it is for a task that couldn't start
on the freed thread (it follows unfinished work, or waits for usage): no session is closed for it, and the clients don't
offer Cut in on such a row.

**Changing a task** (`replace`): its brief is replaced. Waiting: nothing else. Working: its thread's work is closed
the same way and the task starts again from the new brief.

**More for the same session** is not steering: it is a new task with `after`, which that thread takes when it has
finished what it is on.

## Tools (on the `chat` MCP server, replacing the task tools)

- `add_task {title, brief, after?}` → `{taskId, status}`. Refused outside the bot's own chat, in a thread, past 20
  waiting tasks, and for the ninth task added in a row with no message from the user.
- `steer_task {task, how: "first" | "now" | "replace" | "stop", brief?, insteadOf?}`. The user's own words of the
  running turn are added to the task's `notes`.
- `work_status {}` → every task that is live or ended in the last day: status, what it does now, seconds, its
  result.

`work::EACH_TURN` and `work::BRIEF` name `add_task`. Each of the coordinator's turns in its own chat also carries
the box in a few lines (counts, then the live and waiting titles with their ids), so it can answer "what is it
doing?" and place an `after` without a tool call.

A thread's first message is the task (title, brief, words, notes). A thread's last message of a turn is its task's
result and report: the thread's last message in its (bot, thread) conversation, whose conclusion reaches the chat
([work](../../features/work.md#report); `Cmd::TaskReport` until the conversations plan's PR 3).

## API (clients)

`workFirst {botId, taskId}`, `workCutIn {botId, taskId, insteadOf}`, `dropWork {botId, taskId}` (a waiting task, or
one that ended), `stopWork {botId, taskId?}` (one working task, or all; replaces `stopTask`), `retryWork {botId,
taskId}` (a stopped or failed task goes back to waiting, last). `threadEntries {botId, threadId}` and `threadEntry` events
stay: a thread's transcript, by the task's `thread`.

## Wire

- Bot: `work: [task]`, replacing `tasks`: every live or waiting task in dispatch order, then tasks ended in the last
  24 hours (newest first, at most 20). Task: `{id, title, status, activity, thread, wait: {kind, ahead?}, cutIn,
  createdAt, startedAt, endedAt, result}` (`result` at most 280 characters; `activity` is its thread's).
- Bot: `maxThreads`. Set with `updateBot`.
- Absent on an older host: the feature doesn't show.

## Restart, failure, limits

- At host start: a working task whose thread resumes stays working; one whose thread can't goes back to waiting once
  (as a task that was cut in on, from its brief), then fails.
- A worker that fails fails its task with the reason; the coordinator hears it in a report.
- Every hour while a box holds waiting or working tasks, the host looks it over again (`work/sweep.rs`): the
  dispatcher takes a pass, and a working task whose thread runs no turn waits again once, then fails. A turn that
  runs, however long and quiet, is left alone. The hour counts from the box's last change; an empty box sets no
  look. Nothing here wakes an agent unless a task was lost.
- Stopping a working task stops its thread; tasks waiting `after` it become ordinary waiting tasks.
- Tasks ended over seven days ago leave the box for the archive, their thread bots parked; they are deleted only as
  the user's Delete old threads says ([older threads](../../features/work.md#older-threads)).
- Chains: tasks added from a report's turn carry its hops; the ninth is refused.

## Analytics

`work_added {outcome: added | elsewhere | invalid | full | hops | failed, after, source}`, `work_finished {outcome,
agent, minutes, error, source, worktree, kept, worktreeGone, worktreeFailed}` (`source`: `bot`, `routine`, `request`), `work_steered {how, by: bot |
user}`, replacing the `task_*` events. Screen `thread`
(sent as `task` before the rename) is the task's thread view (a thread's transcript before stage 11). A thread's `turn_finished` carries `work`
(its task's source), which is where a task's failure gets its reason (the agent's error, a sign-in, a rate limit);
the box's own failures that should never happen (a box that won't save, a thread that is gone) go to
[error tracking](../../features/analytics.md#error-tracking).
