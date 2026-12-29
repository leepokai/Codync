---
description: Read when you ask why a bot's work is a queue of tasks that its threads take, or why the dispatcher, cutting in, worktrees, the user's messages to a thread or the apps' work rows behave as they do.
status: built
updated: 2026-12-28
---

# Event box

**Now:** [work](../features/work.md), with [how it shows in the apps](../features/work/in-the-apps.md); how it fits with
the chat, groups and locks: [bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)

## Goal

A bot's long work leaves its chat, so the bot keeps answering while it works. Everything it should work on away from the
chat is a **task** in a durable box, and a bounded number of its threads take tasks from it. It builds on background
tasks as merged in 2.48.0 ([its first design](background-tasks-plan-2026-11-15.md)): what was one task, a
second refused, becomes a queue. Reached when a bot takes several pieces of work in a row, they run side by side or wait
in an order the user can see and change in all four apps, and none is lost to a restart.

## Decided

The first design and its stages:

- 2026-11-15: Work waits in a box that is the source of truth, and nothing is refused for being over the ceiling. Why: a second task was refused before, and a thread that dies now leaves its task there.
- 2026-11-15: Six words for work, the same on the wire, in every client and in the bot's tools: waiting, working, needs you, done, failed, stopped. Why: not recorded.
- 2026-11-15: The bot decides what is worth a task and answers short things itself. Why: not recorded.
- 2026-11-15: One number a bot, threads at once, is the only ceiling: none for the computer as a whole, and it is a ceiling, not a target. Why: not recorded. Changed later: Unlimited came on 2026-11-30 (#679), and became the default on 2026-12-12 (#933), with a typed number up to 99 beside it.
- 2026-11-15: A task added during the bot's turn starts when that turn ends. Why: a fork taken mid-turn would carry an unanswered tool call.
- 2026-11-15: To put a task on a busy bot now, a thread gives way: its session closes, and its task starts again later from its brief and notes. Why: a thread's session was never written into then ([steering](event-box/design.md#steering)).
- 2026-11-15: More work for the same session is a new task with `after`, not steering. Why: that thread takes it when it has finished what it is on.
- 2026-11-15: Cut in is offered, and closes a session, only when the task would start on the freed thread. Why: one that follows unfinished work or waits for usage would not.
- 2026-11-15: A task a restart cut off starts again once, then fails. Why: not recorded.
- 2026-11-15: An hourly look finds tasks whose thread runs no turn, and leaves a turn that runs alone. Why: a long, quiet turn is no failure, and no agent should be woken unless a task was lost.
- 2026-11-15: The chat shows only messages and what needs the user, with one capsule as the sign of work; Details is what the bot does, Settings how it is set up. Why: not recorded.
- 2026-11-15: Stages 3 to 10 are all built, under the first design's rules: four clients behave the same, and nothing wakes an agent that has nothing to do. The rule that the user never types into a thread fell with stage 11. Why: not recorded.
- 2026-11-15: A routine's run and another bot's request are tasks too, and their result takes no turn of the bot's own. Why: the chat stays free, and they count under the ceiling. Requests left the box again on 2026-12-10 (#880): they are answered in [the two bots' conversation](../features/bot-collaboration.md#how-a-message-runs).
- 2026-11-15: A run or a request is never started twice, so it never gives way and is never set back to waiting. Why: started again it could act twice; a run's own retry rules decide.
- 2026-11-15: A bot with computer use or Manage the team keeps its runs and requests in its chat. Why: its threads had neither. Replaced on 2026-12-07 (#798): every bot's go to its box, since threads have both under the computer and team locks.
- 2026-11-15: What a thread asks or shares goes to the bot's chat with the task's line, and only a press there answers its card. Why: a message typed in the chat is for the bot. Added on 2026-12-10 (#874): a message in the thread answers it too.
- 2026-11-15: Threads working at once in one repository each get a git worktree; the first keeps the workspace. Codync never merges, rebases or deletes a branch that has work on it. Why: not recorded. Extended by [worktree mode](bots-projects-threads.md).
- 2026-11-15: The thread makes its worktree as its first turn starts, and git runs as a process with a one-minute limit. Why: no git runs under the box's lock, and the limit can stop it.
- 2026-11-15: The host sends the Live Activity and Android's notification a status and a start time, and each client builds the line. Why: the relay passes nothing else.
- 2026-11-15: Memory writes are credited by the acting bot or thread, not by session id. Why: each has one turn at a time, and the turn records its session.

How a thread's session begins:

- 2026-11-15: A thread forks the chat's session where its agent can, on every agent that passed the fork spikes. Why: not recorded. One in a worktree starts from a brief, since no agent was checked to honor another folder on a fork, and a routine's run from its own prompt alone, so it costs and sees what it did in the chat.
- 2026-11-25: No thread forks. Why: the chat talks about much that has nothing to do with the task ([bots, projects and threads](bots-projects-threads.md)). Replaced on 2026-12-19 (#1349): threads and runs fork the chat again.

Talking to a thread, and later changes to the rows:

- 2026-11-16: The user can write to a thread, queue messages there and steer it, and its page opens in place of what listed it. Why: not recorded.
- 2026-11-16: A message to an ended task takes it up again, even past the ceiling. Why: the user asked for it.
- 2026-11-16: The task's report ends with what the user told the thread. Why: the chat's account of the work stays whole.
- 2026-11-16: A routine's run and another bot's request can be read and stopped, not written to. Why: their result has an owner already. Replaced for runs on 2026-12-14 (#1006): they take messages as any thread does.
- 2026-11-16: Each row says where its thread works, and only the thread's page copies the path. Why: the row is one button that opens the thread.
- 2026-11-17: A message that waits as a task's turn ends keeps the task working, so there is one report, not two; Send now shows no `Stopped.` line. Why: under the user's message it read as if their message was stopped.
- 2026-12-01: Slow down near usage limit is off unless the user turns it on (#736). Why: not recorded.
- 2026-12-06: A row that needs the user opens its thread, not the chat. Why: a resend waiting for a usage limit's reset has no card in the chat, so the chat led nowhere.
- 2026-12-06: Threads that take no seat stand under Threads in a dashed card, no longer in a section of their own. Why: not recorded.

## Parts

Built before changes went through pull requests, so most name their commit.

| Part | State | Pull request |
|---|---|---|
| 1. Host: tasks, the dispatcher, the tools, the API, the wire, `maxThreads` | built | `b07ff445a0` |
| 2. Clients: capsule, Details, Settings, cut in, roster, on all four | built | `b07ff445a0` |
| 3. Other sources: routine runs and bots' requests as tasks | built | `e8db683c79`; requests left the box in #880 |
| 4. One view of all bots' work | built | `e8db683c79` |
| 5. A thread asks and shares through the chat | built | `e8db683c79` |
| 6. Voice calls know the box | built | `e8db683c79` |
| 7. Worktrees for threads side by side | built | `e8db683c79` |
| 8. Live Activity, widgets, Android's notification, island and tray follow the work | built | `e8db683c79` |
| 9. Memory credited to the thread that wrote it | built | `e8db683c79` |
| 10. Fork for other agents | built | `e8db683c79`; taken out in `fb9b7893d3`, back in another form in #1349 |
| 11. Talking to a thread, and where it works | built | `7fe27ea07a` |

What each was meant to be and where the build settled it: [the first design](event-box/design.md),
[in the apps](event-box/in-the-apps.md), [stages 1 to 10](event-box/stages.md),
[talking to a thread](event-box/talking-to-a-thread.md).

## Open decisions

None.

## Not doing

- Priorities the user sets on tasks: the box has an order, and First moves a task to its front.
- Preempting a thread without being asked.
- A task the dispatcher gives to a running thread: only `after` joins a session.
- A limit on threads for the computer as a whole: each bot has its own number.
- Merging a thread's branch for the user: Codync keeps it and the report names it.
