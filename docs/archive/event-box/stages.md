---
description: Read when you ask what stages 1 to 10 of the event box each built, where the host settled the plan, or what the fork spikes showed.
---
# The event box: stages 1 to 10

Part of [the event box](../event-box.md). As planned and built in November 2026; what runs now is in [work](../../features/work.md).

## Contents

- [Stages 3 to 10: what each builds](#stages-3-to-10-what-each-builds)
- [As built (host, stage 1)](#as-built-host-stage-1)
- [As built (host, stages 3 and 5)](#as-built-host-stages-3-and-5)
- [As built (host, stages 6 to 9)](#as-built-host-stages-6-to-9)
- [What the checks of stages 8 and 10 showed](#what-the-checks-of-stages-8-and-10-showed)

## Stages 3 to 10: what each builds

Decided 2026-11-15, all of them. Each stage keeps the rules of the [first design](design.md): the chat shows text and what the user must
act on, the user never types into a thread, four clients behave the same, nothing wakes an agent that has nothing to do.

**3. Other sources.** A task says where it came from: `source` = `bot` (today's `add_task`), `routine` (with the
routine's id) or `request` (with the asking bot's id). A routine run and another bot's request (`message_bot`)
become tasks in the bot's box instead of turns in its chat, so the chat stays free and they count under `maxThreads`.
Their result does not go through a turn of the coordinator: a routine task's last message is posted in the chat as
the routine's message exactly as a routine run posts today (title, progress note, follow-ups and alerts unchanged);
a request task's last message is the reply the asking bot receives. They start like any task (a new session and a
brief that carries the routine's instructions or the request). A bot whose `maxThreads` threads are all
busy makes them wait in the box like anything else. Rows show the source as the existing symbol of a routine or
the asking bot's avatar before the title; no new words. `Try again` on a failed routine task runs the routine again.
Rooms (group chats) keep their own path.

**4. One view of all bots' work.** Each client gets one list of every bot that has live or waiting tasks: the bot's
name and avatar as a heading, under it the same rows as its Details (Threads rows then Event box rows, same actions).
It opens from one icon in the roster's header, shown only while any bot has such tasks, with the count of working
tasks; a row's heading opens that bot's Details. Terminal: `E` from the roster (`W` is taken: rename / remove section). Tray and island keep their own lines.

**5. A thread asks and shares through the chat.** `request_decision`, `send_file` and artifacts called by a thread are
no longer refused: the card or message appears in its bot's chat with `data.task` (the same "Work ·
<title>" line as a permission card), the user answers there, and the answer goes back to the thread (`card_actor`
already routes by task). A task waiting on such a card reads `needsYou`.

**6. Voice calls.** A thread's activity joins the call's progress cues (said as the task's title and what it does),
and an approval cue from a thread names its task.

**7. Worktrees.** Per bot setting `threadWorktrees` (Settings > Workspace, "Worktree per thread", on by default, shown
only when the workspace is a git repository). With it on, a thread that starts while another thread of the bot works in
the same repository gets its own git worktree (`~/.codync/worktrees/<bot>/<task>`, branch `codync/<title-slug>` from
the workspace's HEAD) as its working directory; the first thread alone keeps the workspace. Its report names the
branch. When the task ends: a worktree with no changes and no commits of its own is removed with its branch; anything
else that is still there is kept and the report says where it is; one whose folder is already gone (its thread
removed it, as the project's rules asked, or the user did) is noted gone and the report names its branch. Codync never
merges, rebases or deletes a branch that has work on it.

**8. The same line elsewhere.** The iPhone Live Activity, Android's ongoing notification and the desktop island
(face and status dot included) treat a bot with working tasks as working and show the roster's line
(`2 working · 3 waiting`, or `Needs you`).

**9. Memory credit per session.** Turn tracking is keyed by session, so a thread's `edit_memory` and its file edits to
memory are credited to the thread's own session, not the chat's.

**10. Fork for other agents.** The fork spikes run for each installed agent other than Claude; one that passes
forks, the others keep starting from a brief. Results go in the agent's page under `docs/upstream-agents/`.

## As built (host, stage 1)

Where the host differs from, or settles, the [first design](design.md) ([what is built](../../features/work.md)):

- **A thread ends as soon as its task does** when no waiting task follows one of its tasks. So `after` joins a session
  only while what it follows is working or waiting; `add_task` refuses an `after` that names an ended task.
- **Tasks that follow go first** in a pass, before the ordinary ones in `order`: their thread already runs,
  so the ceiling holds.
- A task whose `after` task failed, was stopped or was dropped is an ordinary task, as when its thread is gone.
- **Replace on a working task** puts it at the front without setting `cutIn` (nothing cut in on it).
- **`stopWork` without a task** stops the waiting tasks too, or they would start on the freed threads.
- `workCutIn`'s `insteadOf` is optional, as in the tool: the working task that started last gives way.
- Stopping the bot's turn drops the tasks that turn added, as it dropped the task it started in 2.48.0.
- The restart rule keeps its own mark on the task (`restarted`), so a task the user cut in on still gets its one
  restart.
- `work_steered`'s `how` also takes `drop` and `retry`, from the user's `dropWork` and `retryWork`.
- `threadEntries` answers `thread: {id, title, status, startedAt, endedAt, start}` for the task the thread works on, else
  the last it worked on.
- `wait` is null on a task that isn't waiting. `maxThreads` is on every bot row, groups included (unused there).

## As built (host, stages 3 and 5)

What is built is in [work](../../features/work.md#other-sources); where it settles or differs
from the text above:

- **Wire**: `work[].source = {kind: routine | request, id?}`, absent on the bot's own task. `id` is the routine's
  id, or the asking bot's (absent for a request from another computer or the cloud assistant). A routine row's
  title is the routine's name; a request row's is the request's first line (80 characters). No new API method.
- **A bot with computer use or Manage the team on** takes its routine runs and requests in its box too (built
  2026-12): its threads have both servers, under the computer and team locks.
- **A run or a request is never started twice**: it doesn't give way to a cut in (`workCutIn` with it as
  `insteadOf` is refused, and it isn't picked when none is named), `steer_task replace` refuses it, and the
  restart rule and the hourly look end it at once (a run `interrupted`, so its routine's retry rules decide; a
  request failed) where the bot's own task waits again once.
- **`retryWork`** on a routine's task runs the routine again (a new run, a new task, the old row gone); on a
  request's it is refused. **`stopWork` / `dropWork`** cancel the run or the request. `workFirst` is as for any task.
- **Stop in the chat** stops neither: they are the box's now.
- **A routine's run in a thread starts in a new session with only its own prompt**, as a run in the chat did: no
  fork and no chat so far, so it costs and sees what it did before (corrected after stage 3 first forked it). A
  request starts like any task.
- **A request answered with exactly `(pass)`** gives the asking bot those words, as a turn in the chat did.
- **What those turns could do in the chat holds in their thread**: `request_decision`, `send_message`, `send_file`
  and a request's artifact cards refused (a run's artifact card goes into the bot's chat); the `routines` tools
  (and, from a run, `message_bot`) work as the bot. Stage 5's
  asking and sharing is for the bot's own tasks.
- **A thread's choice card is answered by a press in the chat**: a message the user types there is the coordinator's,
  so it neither answers the card nor ends it (a message the user writes in the thread itself does answer it); the chat's Stop doesn't end it either (stopping the task does). The cases are
  listed in [asking and sharing from a thread](../../features/work.md#asking-and-sharing-from-a-thread).
- **A thread's file and artifact are the bot's** (its files, its Library); only the card or message carries the task.

## As built (host, stages 6 to 9)

What is built is in [work](../../features/work.md) ([memory](../../features/work.md#memory),
[worktrees](../../features/work.md#worktrees), [outside the chat](../../features/work.md#outside-the-chat))
and [voice calls](../../features/voice-call.md#how-the-voice-talks); where it settles or differs from the text above:

- **6.** A progress cue for a task reads `<bot>, in the background on "<title>": <activity>`; the chat's own turn
  and each task at work are said when what they do changed, one line every 15 s. A choice card (`request_decision`)
  is a cue too, the chat's own as well as a thread's; a thread's says it takes a press in the chat.
- **7.** Wire: `bot.threadWorktrees` (true unless set, `updateBot`), `bot.gitRepo`, `work[].worktree = {branch,
  path}` while it is there. **A thread in a worktree starts from a brief, not a fork** (no agent is checked to honor
  another folder on a fork). The worktree is made by the thread as its first turn starts, not by the dispatcher, so
  no git runs under the box's lock. A task that follows another stays in that thread's folder; one that starts again
  reuses its worktree. A stopped task's worktree is looked over when its thread's turn has ended, with no report.
  Git runs through `tokio::process` with an argument list and a one-minute limit per command, not on a blocking
  thread: the limit can stop it. `work_finished` gains `worktree`, `kept` and `worktreeFailed`.
- **8.** The host builds no line: the Live Activity and the ongoing notification get the status and a start time
  only (the relay passes nothing else), so the host's part is the lifecycle. Working means the box holds a task
  that is working or waiting, or one whose report the chat hasn't taken. The same status is `bot.outside =
  {status, startedAt}` on the wire. No alert was added or removed.
- **9.** Keyed by the acting bot or thread, not by session id: each has one turn at a time, and the turn records its
  session. A thread's turn is never the user's own, so a thread adds to memory and never takes out, for the bot's own
  tasks too.

## What the checks of stages 8 and 10 showed

- **8.** Checked by each client's unit tests only: a push-updated activity or notification (status only, no line) and a
  real iPhone's Lock Screen were not seen.
- **10.** The fork spikes ([results](../background-tasks-plan-2026-11-15.md#spikes), and each agent's page under
  `docs/upstream-agents/`) were run for the agents installed on the computer. Codex, Hermes, oh-my-pi and OpenCode
  advertise fork and passed, so they forked; Antigravity, Cursor, DeepSeek Harness, Grok Build and pi don't advertise
  it and started from a brief (Grok Build wasn't signed in, so only its `initialize` was read). The spikes ran
  without Codync's MCP servers: a fork with them attached was not checked for these agents.
