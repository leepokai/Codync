---
description: Read before you change how new words reach work that was handed out (`update_task`, `thread_update`), who may stop or start it again, what its title follows, or what a task's details show.
---
# New words for work that exists

A message to a thread is always read by its [fork](../conversations.md#an-outside-party-and-a-thread): it answers, and
the work goes on. What the thread should *do* changes through its task: `update_task {task, text, title?}` for its bot,
`thread_update` for an outside app and the threads it started. So a thread's own session holds what the user typed
there, its work, and what its forks brought home.

Why each rule is as it is: [what was decided](why-updates.md).

## What the words do

It depends on the task alone (`work/update.rs`):

| The task | Its new words |
|---|---|
| Waits | Its thread reads them with the brief, when it starts |
| Works | Go into the running turn. An agent that takes nothing in the middle of a turn stops for them and goes on in the same session |
| Ended, failed, or was stopped by its bot | It waits in line again with its thread, and its result, kept. When there is room the same session takes the work up and reports again. A thread that is gone starts over |
| Was stopped by the user | Refused: only the user starts it again |

- **Where the thread went on to a later task** (`after`), the words go to that one, since it is the same session, and
  the answer names it.
- **A plan thread** plans on with them. **A routine's run** takes them while it runs; once it ended, its next run is
  what comes.
- **Taking up ended work** counts as one more [hop](../bot-collaboration.md#limits) and stops at the same brakes as
  `add_task` (`usage`, `rounds`). A bot with no thread free isn't a reason to refuse: the task waits.
- **Whoever asked for the change** is brought the report too, once a chat, whatever that chat is called by then
  (`Task::asked_from`). A fork on the bot's page with that thread counts as the bot's chat.
- **Words that waited for a place** when the user stopped the task are stopped with it: what the user then writes in the
  thread is what it goes on with.
- **What was talked about before** comes first: the records the thread hasn't read are read with the words.
- **Who may.** The bot, for its own tasks and its plans, never for a thread the user started. The bot's forks may too,
  unless their turn is [held to a level](../../architecture/permissions.md): such a turn adds, updates and steers
  nothing.

## Talking it through first

The chat is asked to talk a change through before it writes it (`BRIEF` in `work/prompts.rs`): it asks the thread's
fork how far the work is and what the change would touch, then calls `update_task` once with the whole change, saying
what stays and what to finish first. A change one sentence makes clear, one that has to turn the work right away, and one
to work that hasn't started go straight in. That is guidance; the host refuses nothing for it.

A thread's fork that is asked to change the work says that it has to come as the task.

## Stop and start

`steer_task {task, how: first | start | stop, insteadOf?}` says when work runs and takes no words
([steering](../work.md#steering)). The task keeps who stopped it (`stoppedBy`). One from before that was kept counts as
the user's.

## The title

A task has one title: the list, the capsule, the page of its conversation, its record and its report all read it.

- `update_task` and `thread_update` take a `title` for when the old one no longer covers the work. In its own thread,
  the thread changes it with `set_name`, when the user changed the work there.
- **A name the user gave stays** (`titleBy: "user"`): nobody else renames over it, and the answer says so.
- A new title that the user didn't give leaves a `Renamed to …` line in the thread.

## What a task was given

Every client shows a task's **details**: the brief, and under it each word added later, with who said it and when. They
open from the thread's title, and from the row of a task that waits in the event box, which has no thread to open yet.
The terminal opens them with `w` in a thread and `↵` on the row.

`taskWords {botId, taskId, opened}` answers them, from the box or the archive (`work/details.rs`):
`{title, by, name, at, brief, usersWords, later: [{by, name, at, text}]}`, `by` one of `user`, `bot`, `app` (with its
`name`) and `routine`. `work[].later` counts them, so an open page reads them again as more is said. Words from before the
upgrade have no time. An app's words are kept with the level they came at, which isn't in the answer, and what a talk handed on is in its
[record](../conversations/records.md), not here.

In the thread's own transcript, words passed on stay a quote that says whose they are.

## Code

| Path | What |
|---|---|
| `host/src/chat/work/update.rs` | The table above, for the bot and for an app |
| `work/later.rs`, `work/tell.rs` | The list on the task; bringing the words into a session |
| `work/rename.rs`, `work/details.rs` | Titles; `taskWords` |
| `team/control/threads/send.rs` | `thread_update` and an app's `send_message` to a thread |
| `store/schema/into_updates.rs` | The upgrade (schema 24): two lists without who or when become one |
| `TaskWordsSheet` (`.tsx`, `.swift`, `.kt`), `tui/view/task_words.rs` | The details |

Events: `work_updated` (each update, its state and outcome), `work_steered`, `thread_renamed`, `task_words_shown`
([analytics](../../reference/analytics-events.md)).
