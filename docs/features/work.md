# Work: tasks and threads

A bot puts long work in its **event box** as **tasks**. **Threads** of the same bot take them: away
from the chat, each with its own agent process and session, so the chat keeps answering. The chat shows only messages and what needs the user (a thread's approval
and choice cards, the sign-in card its agent needs, its offer to add a fallback, the files and artifacts it shares);
the work shows as one capsule above the composer, and each
task's report comes back as the bot's own message. A run of one of the bot's routines is a task too
([other sources](#other-sources)).

| | The chat | A thread |
|---|---|---|
| The agent working in it ([names](../architecture/file-structure.md#names)) | The coordinator | A worker |
| Session | The bot's main one | Its own: a copy of the chat's, or new and told the chat so far ([how it begins](#how-a-threads-session-begins)) |
| Agent process | The bot's | Its own |
| Transcript | The chat | Its own, read from the task's details |
| Who talks to it | The user | It gets tasks, one at a time; the user may write to the [thread](#talking-to-a-thread) of the bot's own task |
| Its result | A message | Its task's report, which the coordinator turns into a message |

How this fits with the chat, groups, locks and the rest: [bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work). Design: [the event box](../plans/event-box.md), [bots, projects and threads](../plans/bots-projects-threads.md); why a thread is a bot of its own:
[the first design](../archive/background-tasks-plan-2026-11-15.md). Code: `host/src/chat/work/` (`tasks.rs`: the box, its wire shape and what the bot reads of it;
`dispatch.rs`: which task a thread takes next; `steer.rs`: first, cut in, replace, stop, drop, retry; `mod.rs`: a
thread's turn end, the report, host start; `sources.rs`: routine runs as tasks; `thread.rs`: the user's messages to a task's thread;
`tools.rs`: the bot's tools and what a thread may not call; `recall.rs`: `recall_task`; `ask_chat.rs`: `send_message` to `coordinator`; `peer.rs`: [threads talking to each other](#threads-talking-to-each-other); `overlap.rs`: the [overlap notice](#overlap-notice); `sweep.rs`: the hourly look; `watch.rs`: the [watchdog](#watchdog); `worktree.rs`: a thread's git worktree; `fill.rs`: [filling a new worktree](#filling-a-new-worktree); `pull.rs`: its [pull request](#pull-requests); `plan_ring.rs`, `context_use.rs` and `rename.rs`: [a thread's header](#a-threads-header); `thread_model.rs`: [a thread's model](#a-threads-model); `plain.rs`: [threads without a bot](#threads-without-a-bot); `archive.rs`: [older threads](#older-threads); `external.rs`: threads an outside app starts over [MCP](mcp-access.md);
`prompts.rs`: the words); the actor's side is in `host/src/agent/bot/` (`session.rs` for its session, `turn.rs` for the box in the prompt, the worktree
and the report, `queue.rs` for `turn_over`, `updates.rs` for cards, `background_work.rs` and `background_tasks.rs` for [background work](#background-work-left-running)). Git is run through `host/src/git.rs`.

## A task

One piece of work: `id, title, brief, source` (where it came from: the bot or a routine's run;
it decides steering), `chat` (`TaskChat`: `Own`, or `Group({id, name})` for a task the bot added from its chat in a
group, where its report goes back),
`words` (the user's own, word for word), `notes` (what the user said about it
since), `relayed` (what the bot's chat passed on to it since, `send_message` to `thread:<taskId>`), `status, order, after, thread, cutIn, hops, createdAt, startedAt, endedAt, result, report, failure, worktree,
told` (what the user wrote to its thread since its last report), `said` (what it reported before the user wrote to
it again). A bot's tasks are one
JSON list in kv `work.<bot>`; every change to a box is made under one lock (`tasks::change`).

| Status | Meaning |
| --- | --- |
| `waiting` | In the box; no thread works on it |
| `working` | A thread works on it (also while it waits for the network to come back: activity "Waiting for the network to come back", [offline](agent-fallback.md#the-network); it needs no one) |
| `needsYou` | Its thread waits on an approval, a choice, its agent's [sign-in](#fallbacks-and-sign-in) or a usage limit to reset (never saved: a working task reads so while its thread's card is open) |
| `done` | Finished; `result` is what its thread reported |
| `failed` | It could not be finished; `result` says why |
| `stopped` | The user or the coordinator stopped it |

## A thread is a bot of its own inside the host

Everything a running turn touches is keyed by bot id, so a thread is a **thread bot**: a `bots` row with
`threadOf = <bot id>` and id `thread-<uuid>`, its config copied from its bot when it starts (`computer` and `manageTeam` included, kept in step with
the bot's by `work::bot_changed`: the computer lock and the team lock keep the chat and its threads from clashing,
[computer use](computer-use.md), [team management](bot-collaboration.md#team-management)). It has its own actor, agent process, session, transcript, restart mark, fallback state and compaction
record. Its memory and instruction snapshot are its bot's (`BotConfig::as_owner`); its `memory` MCP server is its
own, and reads and writes its bot's memory as the thread's own turn ([memory](#memory)).

No client lists a thread bot. `Store::bots()` leaves them out, `emit_bot` for one emits its bot instead, and its
entries leave as `threadEntry` events, not `entry`.

A thread works one task per turn. When the turn ends the task is done and reported (unless a message of the user's
waits in its [thread](#talking-to-a-thread): that message's turn is the task's end); a thread with no task left ends (its
actor and agent process stop; its transcript stays for its tasks' details, and a message to one of them starts it again). A thread bot no task names any more is
deleted with its transcript; one whose tasks went to the [archive](#older-threads) is parked there instead.

## The dispatcher

The user sets how many threads a bot runs at once, `maxThreads` (1 to 99, or Unlimited, which is the default; `updateBot`). It is
the only ceiling: the computer as a whole has none. Unlimited is `null` on the wire and in the stored config (a config
saved without the field reads Unlimited too; schema 17 wrote the 3 those bots had before into the stored ones, and bots with a number keep it): the bot starts every task it can at once (`dispatch::capacity` counts no seats: `free` is
`usize::MAX`), still one thread at a time near the usage limit where the bot slows down there, and the bot's box lines say so. Apps offer it only where
`hello.unlimitedThreads` is true; an app from before reads `null` as a host without the setting, so it hides **Threads
at once**, never sends it and can't rewrite it, and counts the bot's threads as 3 (`2 / 3`, Free rows, Cut in, which
the host then runs as First). A number would not do: those apps clamp it into 1 to 6 and save the clamped value back. Past 6, the same: an app from before `hello.maxThreadsLimit` (99; absent means 6) shows a number above 6 as 6 and a save of the setting writes 6 back, so a count above 6 only comes from apps that read the limit. In the apps it is the first row of **Limits**: a pair, **Unlimited** / **Specific number**, and for the latter an **At most** field where the user types 1 to the limit (applied on leaving the field or Return; empty, 0 or a number past the limit goes back to what it was; the pair starts the number at 3); the terminal form's ←/→ switch the pair and digits are typed after the number.
Apps that know it show `2 / ∞`, no Free rows, and no Cut in (nothing is ever full). `createBot` takes it too, but no app
sends it there. `work::dispatch(hub, bot)` runs whenever the box or one of its
threads changes: a task added, moved, dropped, stopped or retried; a thread's turn over; the bot's own turn over; `updateBot`; host start. For each waiting
task:

1. **It follows a task** (`after`) that is done and whose thread is still there and idle: that thread takes it, in the
   same session, when a seat under `maxThreads` is free (going on there takes one, as a new thread would). These go
   first, ahead of the ordinary tasks: with every seat taken such a task is first in line (`wait: next`), and its
   thread stays (`dispatch::followed_in`) so it still goes on in that session. While what it follows waits or works, it
   waits (`wait: after`). When what it follows failed, was stopped or dropped, or its thread is gone, it is an ordinary
   task.
2. **Otherwise a new thread starts for it**, lowest `order` first: a thread the user started at once, the bot's own work when the bot is under `maxThreads` (counting only its own), the bot's own turn is over (stopping that turn drops a task it added, and a routine's run shares the actor; a room's turn doesn't: it runs in the bot's chat in that group, which is outside the box and takes no seat, and a task added there doesn't wait for the own chat's turn, [groups](groups-and-replies.md)), and the agent is
   not near its usage limit, for a bot that slows down there (near it, one thread at a time: `wait: usage`; see [the usage guard](#the-usage-guard)).
3. **Otherwise it waits**: `wait: next` for the first in line, `behind` with how many are `ahead` for the rest.
   Nothing is refused for being over the ceiling.

A task that can't start now whatever is free (`dispatch::held`: a routine run while a run of its routine is under way
or the host is stopping, a task whose worktree is still being looked over) takes no place: it reports `wait: next`
and the tasks behind it may start first.

**The ceiling holds**: nothing the dispatcher starts takes the bot's own work past `maxThreads`. A thread waiting on
the user (`needsYou`: an approval, a choice, a sign-in) keeps its seat, so the user's answer never makes one more than
the ceiling. Until 2.55.0 such a thread lent its seat to the next task and went on past the ceiling once answered,
which showed as "6 working; at most 5 run at once". The count can still be over it two ways: a message the user writes
to a thread that had ended ([talking to a thread](#talking-to-a-thread)) works there again at once, and a lowered
`maxThreads` stops nothing that works. Nothing new starts until fewer than `maxThreads` work, and `work::lines` says the
count is over and names both. The host counts `work_over_ceiling` when a reopened thread takes a seat past it (`cause:
reopened`), or should a dispatcher pass ever seat more work past it than it found (`cause: dispatch`, a bug).

A new thread waits for any turn of the bot to end, a routine run's too (it shares its actor); that turn's end looks
over the box again. A bot's chat in a group is no thread of the box: it neither waits for these nor counts toward
`maxThreads` ([groups](groups-and-replies.md)).

A turn's pass comes just before its actor's status changes, so each pass notes which turn ended (`dispatch::turn_ended`,
by when that turn began): when the chat's turn and a thread's end at once, the second pass counts both as over and
starts what waits.

The decisions are one pure function (`dispatch::standings`), which the wire's `wait` reads too.

## Tools (on the `chat` MCP server)

- `add_task {title, brief, after?, folder?, place?}` → `{taskId, status, note, placeNote?}`: puts a task in the box and answers at once.
  `folder` is where its thread works, the full path of any folder that exists (the bot proposes its
  [projects](#where-a-thread-works); `invalid` otherwise); left out, the bot's default project, else its own folder.
  `place` (`here` | `worktree`) is where in a git repository it works, over the bot's [worktree mode](#worktrees);
  left out, the mode decides. A worktree asked of the bot's own folder, or of a folder outside a git repository, is
  left out, and `placeNote` says why; with `after` it says the task works where that one does. Refused
  outside the bot's chats (a routine run: `add_task works only in
  your own chat with the user`), in a thread, outside a room turn in the bot's chat in a group (`add_task works only
  while you answer in this group chat`), while as many tasks
  wait as the bot's **Limit waiting tasks** allows (`limits.waitingTasks`, off by default, 20 unless moved: [usage
  brakes](usage-limits.md#usage-brakes); outcome `full`), when `after` names
  no task that is working or waiting, and from a turn the user didn't start (a task added from a report's turn is one
  round further than that report) while the bot's agent or the one its threads start on is past 90% of its plan (the
  [usage brake](bot-collaboration.md#limits): the user gets a Continue notice; outcome `usage`). Stopping the turn that added a task drops it. Refused
  too in a turn a network rule holds to a ceiling, such as one that reads another computer's answer
  ([ceilings](codync-network.md#ceilings-auto-and-ask)): its work would run without it.
- `steer_task {task, how, brief?, insteadOf?}` → `{taskId, status}`: `first` (a waiting task moves to the front), `now` (it cuts in),
  `replace` (a new brief), `stop`. The user's own words of the running turn are added to the task's `notes`.
  Refused under a ceiling, as `add_task` is. A [plan thread](../plans/plan-threads.md#the-bots-chat-and-its-plan-threads)
  can only be stopped (an open one too); any other `how` is refused.
- `send_message({to:"thread:<taskId>", text, now?})` returns delivery status. Waiting work keeps the words in
  `relayed`. Running work receives a host entry and takes it after this turn, or at its next step with `now:true`.
  A pending user choice still requires the user. See [message routing](conversations.md#sending-a-message).
  For a done or failed task the default is a question to its fork. The receipt includes a request ID. It takes
  no work seat, changes no task result and never delivers a conclusion into that thread. Only an explicit
  `intent:"resume"` (without `now`) asks to reopen the task. The thread's actor starts again and resumes its
  session where the agent can (else a new session is told the work first, `prompts::picked_up` with `Writer::Chat`:
  it says the chat passes this on, and leaves the words out of what was said before, as they follow as the message),
  and the words are that turn's message; its end is the task's end and its report comes again. So a thread that ended waiting on CI is
  told to go on, in the session that holds the work, instead of a new task starting over. Unlike the user's message it
  keeps to the bot's ceiling as the dispatcher counts it (`full` while `maxThreads` of its work runs, or is still stopping) and counts as one more hop, as a task added
  from a report does (near the usage limit: the usage brake's Continue notice, refused as `usage`). A thread that has since gone on to a task that followed
  it (`after`) gets the words there, in the same session (with `now`, at its next step). A task in the
  [archive](#older-threads) whose thread works on a task that followed it is told there the same way: it stays in
  the archive and takes no seat or hop check. One with no follower comes back to go on once it may and there is room;
  refused, it stays archived. Refused for a
  stopped task (`stopped`: add a new one), a thread that is gone (`gone`), a thread the user started (`users`; a
  [plan thread](../plans/plan-threads.md#the-bots-chat-and-its-plan-threads) opened from the chat aside), and under a
  ceiling, as `add_task` is. The answer to a thread's `send_message` to `coordinator` goes the same way but never reopens an ended task
  (`ended`: that answer came too late). Each report the bot reads names its
  task's id, so it can tell that thread to go on. Delivery is asynchronous
  ([conversations](conversations.md#task-delivery-and-scheduling)): the bot never waits on a thread, which
  answers what it is asked in its report, or asks the bot itself with `send_message` to `coordinator` in their conversation; what a thread
  is doing now, `work_status` and `recall_task` show ([phase](#phases-and-whose-move-it-is)). Counted in `work_told`.
- `send_message({to:"coordinator", text})` asks from delegated work. A direct user turn cannot ask its coordinator.
  [Asynchronous](../architecture/conversation-runtime.md): the call hands the question over and returns at once
  (`{asked: true, note}`). It goes to the bot's side session in the conversation its task came from (a task started
  in a two-bot conversation asks there), else in the (bot, thread) conversation `add_task` opened, opened here for a
  thread an outside app started (`team::conversation::handed`). That side session, a fork of the bot's
  chat, answers from what it knows: its final message is the answer (`ask_chat::told`), which goes to the thread
  as urgent words with `now:true` do, at its next step or as a turn of its own. There is no `answer_thread` any more:
  replying is answering. The side session can't put a card in front of the user: what only the user can decide, it
  says so in its answer and the thread asks them on its own card ([below](#asking-and-sharing-from-a-thread)).
  Meanwhile the thread goes on with what doesn't depend on it, or ends its turn: a turn that ends while its question
  is open doesn't end the task, which waits for the answer (phase `awaiting`, `chat`; the agent's `Held::Question`)
  and goes on with it in the same session. The answer closes the wait first, so the turn it starts never finds it
  still open. A thread may ask again before an answer came: the newest question is the one it waits for, and an
  earlier one's late answer still reaches it as words. An answer to a task that ended is refused (`ended`). For a
  task the chat handed out and a thread an outside app started; the wait goes when its task ends or is
  set aside, and outlives a host restart, which has the question [asked again or gone on
  with](conversations/restart.md). An app's question carries its level, and the side session's turn is
  held to it; the bot's own chat never is ([permissions](../architecture/permissions.md#who-talks-to-whom)). The question
  is a message of the conversation, at the level its turn carried, in the [round](conversations.md#rounds) that is open
  there or a new one, and its
  [capsule](conversations.md#capsule) is in the bot's chat (**Asked by**, with the app's name for an app's thread) and in
  the thread (**Asked**, which the answer joins); it reads failed or cancelled when it closed unanswered. When the side
  session's turn on the newest question is stopped (Stop in the conversation), fails, passes or never runs, the
  question closes and its thread is told to go on without it (`ask_chat::told`). Counted in `chat_asked` and
  `chat_answered`. The answers and the report all go into the conversation. The thread's work holds no round, so the
  bot's chat hears of a question only what the side session hands on ([conclusions](conversations.md#conclusions)), and
  always of the report. A message to a thread waiting on the user's card still queues its words, and its note says they
  don't answer the card: only the user does.
- `work_status {}` → `{tasks: […]}`: every task that is working or waiting, and those ended in the last day: status, what its thread
  does now, why it waits, its [phase](#phases-and-whose-move-it-is) (`phase`, `awaiting`, `next`), seconds, result.
  A plan thread's row adds `kind: "plan"` (an open one reads `status: "open"`), `planVersion` (its latest saved plan) and `workStarted` (the tasks started
  from it) ([plan threads](../plans/plan-threads.md#the-bots-chat-and-its-plan-threads)).
- `recall_task {task?, query?, before?}` (`work/recall.rs`): the bot looks back at its tasks, ended ones too, from
  its box and the [archive](#older-threads) (tasks that ended in the last 30 days, the newest 200). With `task`: its brief, `usersWords`, `usersNotes`, `chatPassedOn`, whole result,
  `after`, `followedBy`, local times, while it works its [phase](#phases-and-whose-move-it-is) as `work_status` gives it, and a page of 30 of its thread's steps (user, agent, notice, tool and card lines,
  each cut at 600 bytes) with `earlierSteps`, the `before` for the page before; none once the thread is gone. With
  `query`: the tasks whose title, brief or result has it (any case); with neither, the latest; 20 at most, each result
  cut at 280 bytes. Read only: allowed under a ceiling.

### Naming the tools

The event box owns `add_task`, `steer_task`, `work_status` and `recall_task`. Messages use
[`send_message`](conversations.md#sending-a-message). Use the task ID from the box as `thread:<taskId>`.
The host checks the actual session even when forks share a cached tool list. A thread can ask a working
sibling and inspect peer status. It cannot manage the box. A plan can use only its plan and read tools.

A thread may start [dev servers](dev-servers.md). They are its bot's: listed on the bot, stopped there, counted toward
its limit, and so is what the thread's agent leaves listening through its own shell. The approval card is the thread's,
in the chat like its others.

The bot's instructions carry `work::BRIEF`, and each message in its own chat ends with `work::EACH_TURN`: with the
instructions alone a real agent did 90 seconds of reading in the chat's turn (checked with Claude on 2026-11-15; with
the line it handed the work on, and answered a quick question itself). On a known harness each of those turns also
carries the box in a few lines (`work::lines`: the counts and how many run at once, then each working and waiting
title with its id), so the
bot can say what it is doing and place an `after` without a tool call.

## Steering

- **First** (`workFirst`, `steer_task first`): a waiting task moves to the front. Order only.
- **Cut in** (`workCutIn`, `steer_task now`): the task moves to the front. With every thread busy a working task
  gives way (the one named with `insteadOf`, else the one that started last; never a thread the user started, which
  takes no seat, so naming one is refused): its thread is stopped and deleted, and it
  waits at the front, behind the task that cut in, with `cutIn` set. It starts again later in a new thread and session,
  told that the work was begun before. With a thread free, cutting in is moving first; so it is for a task that
  wouldn't start on the freed thread (it waits for usage, or no working task can give way), and the clients don't offer
  Cut in on a row that waits for usage or follows unfinished work. A task that follows unfinished work (`after`) stops
  following it when cutting in lets it start: it starts in a thread of its own, in the project that work was given; the
  work it follows never gives way to it (naming it in `insteadOf` is refused), so with no other seat to free it keeps
  following. `steer_task now` answers a task that still waits with a `note` that says why (`steer::still_waits`): it
  starts when the bot's turn ends, the agent is near its usage limit, no working task can give way, it still follows
  unfinished work, or it is held. A held task (a routine run behind its routine's run, a task whose worktree is being looked
  over) still shows Cut in, which only moves it to the front.
- **Replace** (`steer_task replace`): the brief is replaced. A working task's thread is closed the same way and the
  task starts again from the new brief, at the front (`cutIn` stays as it was).
- **Stop** (`stopWork`, `steer_task stop`): the task is `stopped`; a working one's thread is stopped. Without a task,
  `stopWork` stops every task that is working or waiting. Tasks that followed a stopped one become ordinary.
- **Drop** (`dropWork`): a waiting or ended task leaves the box, with its reports. A working one is refused: stop it
  first.
- **Try again** (`retryWork`): a stopped or failed task goes back to waiting, last, and starts in a new thread. What
  went wrong before is no longer told.

A thread that gives its task up is told to stop; when its turn has ended, the dispatcher clears it away. Until then it
still counts toward `maxThreads` (`dispatch::capacity` counts a thread whose turn runs with no task at work), so the task that replaces it
waits rather than run beside it. The dispatcher starts a planned thread, and hands work to one, under the box's lock and
only while the task is still on it, so a Stop that came in between wins.

## Talking to a thread

The user writes to the thread that works, or worked, one of the bot's **own** tasks, as to a chat (`thread.rs`). The
thread is a bot with an actor, so the message is a user entry in the thread's own transcript and goes through the
chat's own queue: nothing here is a second copy of it.

- **`send {botId, taskId, text, attachments?, clientNonce?}`** → `{entry, reopened, queued}`. The caller names the bot and its
  task, never a thread: the task must be in that bot's box, and `send`, `steer` and `unqueue` refuse a thread's own id
  as `botId` (`unknown bot`). Files go as in a chat: each is first sent with `upload {botId, taskId, …}`, which
  puts it in the thread's own uploads (`uploads::root` of the thread bot, under the host's data folder, never in a
  worktree, and deleted with the thread bot), and the thread's agent gets their paths. `readUpload` reads one back by
  the entry's `botId` (the thread's); the task's report and a session that picks the task up name the files after
  the user's words (`(sent files: …)`). `work[].talkFiles` says a thread takes files: clients show their + (and take
  drops and pastes) only then. No quote or call (`a thread takes no quotes or calls`). `entry`
  is the message as the transcript holds it (`botId` is the thread's id); the same `clientNonce` again answers the
  same entry, with `reopened` and `queued` null.
- **While the thread's turn runs** the entry is `status: queued`, as in a chat, and leaves as `threadEntry` events like
  the rest of the transcript. **`steer {botId, taskId, entryId}`** sends it now: into the running turn where the
  agent can (`_session/steering`), else the turn is stopped for it. **`unqueue {botId, taskId, entryId}`** takes it
  back (`status: cancelled`, `removed: true`; `threadEntries` no longer lists it), and **`recallQueued {botId, taskId,
  entryId}`** brings it back to the thread's box to edit, as in a chat ([turns](context-and-memory.md#turns)). With no turn running the message
  starts one. The statuses are the chat's: `queued`, `sent`, `cancelled`, `failed`.
- **What the chat passes on** (`send_message` to `thread:<taskId>`) is a message in the thread too, the host's (`from: host`, `relay: true`):
  the thread reads it marked as passed on from its chat, and it never counts as the user's own words in the task's
  report. Clients quote it as what the thread was told.
- **Queued user messages** start a separate local turn. The delegated round's report contains only its own
  result. Neither the separate question nor its answer or attachment names are appended to that report.
  Steering into an existing delegated turn keeps the original destination. A decision answer stays part of the
  work that requested it.
- **After it ended.** A done, failed or stopped task whose thread bot still exists (it is kept with the task, in the
  [archive](#older-threads) after a week, until the user's `threadKeepDays`) takes a message too. The first one reopens it: `working` again, under Threads, `startedAt` now, counted
  among the bot's running threads even past `maxThreads` (the user asked), so the dispatcher starts nothing else while
  the bot is over its ceiling, and neither it nor the hourly look ends the thread. The thread's actor starts again and
  opens its session as an actor does after a restart: `session/load` or `session/resume` where the agent can, so
  the session holds the work; else a new session that is told the task first (`prompts::picked_up`: title, brief,
  the user's words and notes, what it reported; not when a fallback's recap of the conversation already told it,
  [agent fallback](agent-fallback.md)). A worktree that was kept is its folder again; one that was
  removed or is gone leaves the thread in its folder (`Task::folder`). The answer stays in the thread. The task keeps its result and notes for
  recall. Its saved `replyTo` is `thread` for this round, so it creates no report, even on failure or restart.
  A new delegation from the bot (`intent: "resume"`) restores `source`, and so does the task starting again in a new
  thread (tried again, gave way or got a new brief). An answer to a decision or a thread's question keeps the existing
  destination. The preceding delegation keeps its own report. A
  restart or the hourly look that cuts a reopened task's turn off, where the session can't be picked up, ends it
  `failed` (`restarted` is set as it reopens): the work was done once and isn't started again from its brief.
- **What the thread hears.** The user's words as written, then one line saying the user wrote them in the task's
  thread and to answer there (`prompts::in_thread`), also when Send now hands them
  into the running turn. In a thread an outside app started, both that line and the thread's opening name the app
  instead (`WrittenBy`), and say its words never give the user's permission. What a thread may not call it
  still may not (`add_task`, the `routines`, `team` and `manage` tools), and it still only adds to memory.
- **While a delegated task is running.** Its one report ends with what the user wrote to the thread since the task's last report
  (`Report.told`): the newest five messages, each cut at 280 characters, in a line that says they are the user's own
  words and not the thread's. Only what reached the thread counts: a message taken back, dropped by Stop or failed by
  a restart isn't there. Nothing is added when the user wrote nothing. The same words join the task's `notes`, so
  a session that starts the task again reads them: once per turn (a turn a fallback retries doesn't add them again),
  and never the opening message of a thread the user started, which its brief already holds (`prompts::opening`).
- **A routine's run takes messages** as any task's thread does (the bot's `send_message` to `thread:<taskId>` too, `now`
  included; [threads talking to each other](#threads-talking-to-each-other) as well), and is renamed, given a model
  or permissions the same way: it is a task thread with its routine's parts on top (its trigger and time limit, its
  result posted as the routine's message, `send_message` to `user` refused, no restart after a crash, retry as a new run). What
  the user wrote to it while it ran heads the run's result, quoted under `While it ran, you wrote to it:`
  (`prompts::run_result`, as a task's report carries `told`; an outside app's messages aren't the user's and stay
  out, and the run's own words come last, so a `(pass)` run stays silent); what the chat passed on before it started follows the
  routine's prompt (`prompts::run_prompt`). Another bot's answer to its `send_message` to `bot:<id>` comes back to it too ([runs and other
  bots](routines.md#runs-and-other-bots)). Once its result is posted, a direct follow-up stays in its thread.
  When the bot reopens the run, it gets a report (`sources::run_over`: asked for a report
  when it says nothing, and never silent). A run whose result its routine couldn't save yet (the next host start
  tries again) stays ended until then (`"<title>"'s result isn't saved yet: write to it once Codync has restarted`). The host says so in `hello.routineRunsTalk`; clients show `Read only: a
  routine's run` only for a host without it (whose runs say `talk` false), never for a current host's run that has
  no thread yet. A task that hasn't started has no thread yet (`"<title>" hasn't started yet: there is nothing to
  write to`), and one whose thread is gone can't be picked up (`"<title>" ended too long ago to write to: add new
  work instead`). `work[].talk` says which tasks take a message, so no client guesses.
- **What the thread shares stays in the chat.** Its cards, files, voice notes and artifacts are the chat's entries
  ([below](#asking-and-sharing-from-a-thread)), answered, downloaded and opened there. The desktop and the phones show a thread in the chat's form (desktop
  `ThreadChat`, iPhone `ThreadChatView`, Android `ThreadChat.kt`): each of these is the chat's own row, in time order
  among the thread's own entries, the same entry of the bot's chat, answered, downloaded and opened in the thread as in
  the chat ([UI conventions](../design/ui-conventions.md)). The terminal's thread page draws each among the steps as
  the chat draws it (`view::transcript::shared_entry_lines`), and a waiting card answers there with the chat's keys
  (`y` / `a` / `n` / `N`, `F1`…, `1`–`9`; `C` its agent's [sign-in](#fallbacks-and-sign-in)), the picked one first,
  else the newest; on a picked file or artifact `o` opens it and `f` saves it, and `↵` opens the chat at it.

With the rest:

| What happens | A message in the thread |
| --- | --- |
| The thread waits on a card (`needsYou`) | It answers the card, as a typed answer does in a chat ([choice cards](chat-messages.md#choice-cards)): the open `request_decision` card closes as answered in the user's words (or the option they named) and the message reaches the agent quoting the question, in the turn that runs or as the next one; the agent's own question takes it as its answer when it fits, else ends (`other_message`) and the message runs after its turn. The task no longer reads `needsYou`. What the bot or an app writes to the thread leaves the card open |
| **Stop** on the task | The messages that waited are dropped (`cancelled`, **Not sent — stopped** in a client), as a chat's Stop drops its queue |
| The task gives way (cut in) or gets a new brief | Its thread is closed; what waited and no turn took goes with the task as `notes`, so the session that starts it again reads it, an answer with the question of its card. The entries end `cancelled` |
| Host restart | A waiting message goes to the thread again, behind the turn it picks up. One whose task no longer works is `failed` |
| The task's thread is on a task that followed it (`after`) | The message goes to that session and waits behind its turn; the ended task isn't reopened |

### A thread's model

The user switches what one of their threads runs on from the model chip in the thread's message box
(`setThreadModel {botId, taskId, model: {id, options}, backend?, loginProfile?}`, `chat::work::thread_model`), as a
bot's chat switches the bot's: the model with its settings (effort…), and with `backend` the agent and its login
(`loginProfile`, none or empty: the agent's default login). The panel lists the models of the thread's agent, and in
its rail (desktop) or agent menu (phones) every installed agent's signed-in logins, as a bot's chat does: another login
of the same agent is a choice of its own there ("Claude Code · Work"), for a thread that hit one account's usage limit.
Another agent starts on its default model; another login of the same agent keeps the model. Only that thread changes:
the task's `setup` takes it (`backend`, `loginProfile`, `model`, kept across a host restart), so a thread still waiting
starts on it, and a thread already there is saved and reconfigured, which starts its agent again on it after a turn
that runs. The pick **heads the thread's chain**, with the bot's chain behind it (`Setup::over`, `fallback::chain`:
the bot's own agent first, then its fallbacks, the pick's login left out; another agent runs without the bot's command
or Fast mode): a pick that hits a limit falls back along the bot's chain and comes back to the pick once it recovers.
**Follow the bot** (`setThreadModel {botId, taskId, follow: true}`, `hello.threadFollow`, offered while the row says
`pinned`) drops the pick: the bot's own agent, login and model head the thread's chain again. The conversation goes
on:

- **Another model on the same login**: a new session told the thread so far as its own (`Change::Model`).
- **Another agent**: a new session told a recap of the thread (the user's words, what it did, the ledger), as a bot's
  chat after the user switches its agent ([agent fallback](agent-fallback.md), `handoff.rs`), with the same
  `agentSwitch` line in the thread ("Context handoff pending: Claude Code → Codex", then "Context handed off").
- **Another login of the same agent**, whose logins share their sessions (`Agent::shares_sessions`: every agent but
  OpenCode and Devin): the agent starts again on that login and reopens the session it was in (`Owed::resume`); the
  line ends as "Same session" (`agentSwitch.resumed`). When the session doesn't open there, the new session hears the
  thread so far instead (a thread's own pick-up of its work, `work::picked_up`, where it gives one) and the line
  doesn't say "Same session".

What is owed is kept (`fallback.handoff.<thread>`), so a host restart in between still carries it. A thread whose
actor isn't running (it ended, or came back from the archive) owes the same when it is switched
(`agent::bot::owe_switch`): its saved session is let go for another agent, kept for another login of the same one; one whose worktree went
moves back to its task's folder first, as a message to it does.
Refused, with nothing changed: an agent
that isn't installed (`not_installed`); a login known to be signed out (`signed_out`: the computer's last check, so a
login that expired since fails at its next turn and asks to sign in there, as any turn does); a login profile of
another agent. A thread that ended over a week ago comes back from the archive first, as a message to it does. Each
task's row names the model its thread runs on, or will (`model`, `loginProfile`), an older thread's row too
(`olderThreads`); `hello.threadModel: true` on a host that takes the switch, `hello.threadAgent: true` on one that
takes `backend` (an older host's clients offer only the thread's own login). A thread on a fallback agent shows that
step: its row's `model` and `loginProfile` are the step's (with `runsOn` and `fallback`). Its row's `permissions`
(`{mode, own?}`, `tasks::Runs::put`) say how it is approved: `mode` is the one it works in on the agent it runs on,
its bot's threads' (`work::follow`) or, with `own`, settings of its own (`tasks::own_of`), and on an agent that lacks
it that agent's stand-in by its last read model list (`codync_agent::modes::in_effect`); `null` is the agent's
default. `fastMode` and `compaction` on the row are the rest of its panel's footer as it works now. The footer changes
them ([a thread's permissions](#a-threads-permissions-fast-mode-and-compaction)). A pick there heads its chain
like any other (a model alone is a pick of the login it runs on), and a picked login that rests stops resting, as
**Switch back** ends it: a running actor gets `Cmd::SwitchBack` and moves now when idle, else after the turn that runs;
with none, it starts there next, told what the fallback did. **Switch back** itself (`switchBack {botId, taskId}`)
moves it back to its head. The switch is saved under the box's lock, and a new thread
starts from its row as saved under that lock (`dispatch::begin`), so a switch made while it starts reaches it. The
terminal shows no model chip in a thread, as it shows none in a bot's chat: a bot's model is set in its setup form
there, and a thread has none (it shows the step and its head in the thread page's header, `b` switches back, `F`
follows the bot). Event: `thread_model_switched` (with `agentChanged`, `loginChanged`, `onFallback`: `no`, `stepModel`
for a pick of the fallback's own login, `left` for another, `follow`, and `threadSettings`).

With [Thread settings](#thread-settings) on, a model picked in a thread also becomes the threads' agent, as a pick in
a bot's chat becomes the bot's own: first of their chain, with the settings picked (a step the chain has keeps its
command), the agent that led them first behind it and the rest after, without the pick's login
(`chat::work::thread_chain`); new threads start on it. While Thread settings are off a pick stays the thread's own: no
default or chain changes, and the chat's never does. A pick that runs out of usage falls back along the chain as any
thread does.

### A thread's permissions, Fast mode and compaction

The footer of a thread's model panel is the chat's: **Permissions** (the modes of the agent it runs on), Standard /
Fast (where the agent has Fast mode) and **Summarize long chats** (where the bot's agent reports its context use), each
a menu (`setThreadOptions {botId, taskId, mode?, fastMode?, compaction?, follow?}` → `{applied}`,
`chat::work::thread_options`, `hello.threadOptions`). The bot's chat never changes. Where a change goes:

- **Thread settings off**: the thread keeps it as its own (`Setup::approval`, `fast_mode`, `compaction` on each of its
  tasks, as a thread the user started with approvals of its own keeps them), so the bot's other threads stay as they
  are and a later change of the bot's passes it by. Its row says `permissions.own`, and the panel offers **Use the
  bot's settings** (`follow: true`), which drops what it keeps of its own. A task of the thread brought back from the
  archive takes what the thread keeps now, not what it kept when it left (`archive::bring_back`).
- **Thread settings on**: it is the bot's threads' (`threadMode`, `threadFastMode`, `threadCompaction`, saved through
  `updateBot`), so this thread, every thread that keeps none of its own and every new one take it (`applied:
  "threadSettings"`); the thread drops its own of that setting. Fast mode picked in a thread that runs on another
  agent than the threads' (a fallback, say) stays that thread's own: the threads' Fast mode reaches only threads on
  the threads' agent (`work::follow`), and a change of Fast mode alone there is `applied: "thread"`.

The thread switches at once, as a change of the bot's reaches it (`Cmd::Reconfigure`: a running turn from its next
tool call where the agent can). Refused: a plan thread (`read_only`; its footer reads Read only). Event: `thread_options_set` (`mode`, `fastMode`, `compaction` kind, `follow`,
`applied`).

## How a thread's session begins

A thread's session is a fork of its bot's chat (`session/fork`, `Actor::conversation_start`): it knows what the chat
knows, and its first turn reads that history from the prompt cache ([append-only](../architecture/prompt-format.md#append-only)).
The user decided this on 2026-12-19, over the earlier rule that a thread starts from its brief alone: a thread
without the chat's context spends more tokens finding out what the chat already knew. The brief still says what the
task needs (`work::BRIEF`): the chat may have talked about many things the task has nothing to do with.

The fork keeps the chat's instructions and tools to the byte. What the thread is comes as the first message after
the copied history: a `codync_note kind="forked_chat"` saying it is a thread now, then its own instructions
(`chat::context::render_thread`, by the task's `Source`), then its task's message. That note comes again after a
compaction.

A thread starts a new session instead, told its own instructions as its system prompt (or `<bot_profile>`) and then the
chat so far, when it can't be a fork: [when, and what it hears](agent-fallback/session-that-cant-fork.md).

What its own instructions hold depends on where its task came from:

| Task from | Told who the bot is | Told where it is |
| --- | --- | --- |
| The bot (`add_task`) | No: the task alone (`context::TASK`); memory is looked up with the `memory` server | Its folder; its last message is its report |
| The user (`startThread`) | Yes: name, description, memory opening | Away from the chat; the user reads it here |
| A routine's run | Yes | Running a routine; its reply is the run's result |

Every thread is also told it runs inside Codync, that Codync's instructions are defaults the user's own settings
and instructions outrank where they conflict (`context::PRECEDENCE`), its folder (the bot's, a project, or a
worktree Codync made), how it talks (Messages: `outbox::instructions(true)`), how dev servers work, the bot's skills
and the compaction keep-list.

**Tools.** A thread gets its bot's chat's servers and tools, the same list (`Actor::home`, `mcp::chat_tools`): one
list for every chat of the bot's, so a fork's is its source's. The host refuses at the call what a thread may not do
there. Ordinary work threads can use `send_message` to `user` in their own window. A delegated report
remains separate. The restricted tools include `react`, `save_skill`, the box's other tools,
the profile's and the fallbacks' (`work::chat_only`, counted as `thread_tool_refused`); `routines` outside a routine's
run, and `team` beyond asking another bot, on its bot's own work (`work::acting_as`). `send_message` to `thread:<taskId>` and `work_status`
are its own there ([threads talking to each other](#threads-talking-to-each-other)), and `send_message` to `coordinator` is a thread's
(the chat's call is refused). A plan thread and an outside app's sandboxed thread list them too: in Codync's sandbox
the host refuses what they may not do (a plan thread reads and plans; an app's thread has what its app was given),
and a connector or a project's server answers there with the listing the chat got, never running in the sandbox
([append-only](../architecture/prompt-format.md#append-only)).
Its instructions are kept with its bot's sessions (`context::resolve` keys by `BotConfig::owner`), and a profile
update is announced only to a thread that was told who the bot is.

A thread's message for a task says what it is, gives the brief, the user's own words and what they said since, and
how its words reach the user (`prompts::task_prompt`). A task that follows another is the thread's next message in
the session it has.

## Report

When a thread's turn ends, its last message is its task's `result`, the thread's last message in its (bot, thread)
conversation (`work::deliver`): the bot's side session there reads it, in the [round](conversations.md#rounds) that is
open there or a new one, though the thread may already work on its next task. Once that round is over, what the side
session handed on, or else the report as it came, is a turn of the chat, named after the task it reports on
(`Cmd::Conclusions`; conclusions that wait together are one turn, [conversations](conversations.md#conclusions)).
A report on work the side session handed out to answer somebody goes into that answer instead, or is it if no turn read it. A routine's run reopened by the bot reports the same way. Direct follow-ups to ended tasks stay in the thread.
A task added from the bot's chat in a group reports back there instead, where the bot speaks up in the room
([groups](groups-and-replies.md#speaking-up-by-itself)). Any other report with no conversation to take it (it couldn't
be opened, the bot left the group, or its side session's turn there never ran, failed or was stopped) comes
home as a conclusion of its own (`team::conclusion::report_home`): the chat shows a settled
[capsule](conversations.md#what-the-capsule-says) named by the task, red when it failed, and its turn reads
the report's words (`"<title>" finished in the background: …` or `"<title>" did not finish: …`) at the level its
thread's turn was held to, framed and never held, as any conclusion. The bot's reply is an ordinary message; a turn
on a conclusion that carries a report of its own work alerts as a report the user waits for (`AlertSource::Report`,
which sounds at the Important level), one on other conversations' conclusions as a continuation; `(pass)` stays
silent. Since the report comes by itself, the bot is told not to set a
[follow-up](follow-ups.md#not-for-the-bots-own-tasks) to wait for a task, and one it sets while its tasks are under
way says so in its answer. Each report is kept on the task until the turn that read it ended, or its conclusion is kept: a
host restart before then sends it again. A conclusion waits in the store until a turn of the chat read it to its end: a
Stop keeps one still queued for its turn (a bot ⇄ bot conversation's too), and one whose turn was stopped or failed is
read with the chat's next conclusions or at the next host start. The chat's turn carries the report's chain on
(`Conclusion::hops`), so the [usage brake](usage-limits.md#usage-brakes) still sees a lead that keeps handing work on.
A task the user stopped reports nothing. Reports are `from: host`: memory and dreaming don't take them as the user's words. A
report of a task that worked in a [worktree](#worktrees) says where its changes are (the branch and the folder,
unless its report says it merged them as the project's own rules ask), that the worktree had none and was removed,
or that its folder is gone (`Left::Gone`: its commits stay on the branch), and ends with what the user wrote to its
[thread](#talking-to-a-thread) meanwhile.

A task that doesn't finish reports why, the same way: its thread's agent couldn't start (`it could not start: …`),
failed mid-turn, or ended short of `end_turn`. Every way a thread's turn ends goes through `Actor::turn_over`, so no
task is left working with nothing behind it.

### Background work left running

A thread whose turn ends normally (`end_turn`) while work it started in the background still runs hasn't finished
its task: its last message is a progress line ("started the review, waiting for it to finish"), not a report, and
ending the thread would stop its agent and what runs inside it (#634). The task prompt already says not to; the host
also checks, as a fact, never from the message's wording (`Actor::left_running`, `agent/bot/background_work.rs`):

- what the agent itself [reports running in the background](#background-work-its-agent-reports) (Claude's adapter,
  [Codex's on Windows](../architecture/native-adapters.md#commands-codex-leaves-running)): then nothing else is checked,
  since the agent says when that work ends;
- otherwise, a process the agent runs detached, in a session of its own (`background_work`), that wasn't there when the task's
  round began (`Actor::detached_before`, noted as its first turn starts and kept while the task goes on with what a
  turn left running), where nothing listens: a server left listening is meant to stay and shows among the bot's
  [dev servers](dev-servers.md). A session that only runs Codync's MCP servers, behind a helper process the agent
  started them with (Freehand), is the agent's own and doesn't count (`wraps_codyncs_server`). Unsure counts as
  nothing, so no task waits on a guess; Windows can't tell (no sessions there).

Either way the task stays working (`Outcome::Waiting`, `work::finished`) in the [`background` phase](#phases-and-whose-move-it-is):
its last message is kept as progress (`Task::progress`), no report goes out, and the agent and its session stay as
they are (`release_spent` and `stop_spent` are skipped). What runs detached shows as the thread's background work
(`runtime.background`, an `other` entry with id `detached`, `note_left_detached`), so its thread counts as busy and
every client shows the capsule; the actor looks every 15 s whether it still runs (`tend_detached`,
`still_detached`; a look that can't tell keeps waiting), and once it ended, or after 4 hours (`DETACHED_MAX`: a
watcher never ends; what runs then no longer counts as left running), the host asks for the report (`settling`). A message the user wrote to the
thread that still waits comes first (`thread::unheard`).

### Background work its agent reports

A thread's Claude session asks its adapter to report the work it runs apart from its turn (`Background::Reported`
in `agent/bot/launch.rs`: `_meta.jetbrains.air` with `asyncTasks` in `initialize`'s `clientCapabilities._meta`, so
once for the agent's process; a chat's asks for [its own turns apart](chat-messages.md#turns-the-agent-begins-by-itself) too). The adapter then sends `async_task_*` updates, which the `codync-agent` crate reads as
`Event::Task` (`events/task.rs`): a command sent to the background, a workflow (Claude's `Workflow` tool), a
monitor, and a turn the agent begins by itself to answer what such work said as it ended. In this mode the adapter
leaves out what a tool call's later updates said before (`_meta.claudeCode`) and a permission request's kind and
diff; the crate puts them back (`acp/calls.rs`), so every event reads as from any other client.

- **The list.** What runs shows in the thread's `runtime.background` (`hub::BackgroundTask`: id, kind, name,
  activity, since when) and on its task's wire row (`background`); a workflow's progress updates its activity
  (`Count: two`). Every client shows it as a capsule over the thread's composer (`Background · <name> · <activity>`,
  or the names of several, with the time). A background subagent is listed too (`other`); its first step after the
  turn that launched it opens one of the agent's own (below), which lasts until it is done.
- **The task waits.** A turn that ends while something in the list runs ends `Outcome::Waiting`
  (`Actor::left_running`, `Left::Reported`): its last message is kept, no report goes out, the task stays working
  (its thread counts as busy, `dispatch::thread_state`, so the hourly look doesn't take it for lost) and the thread
  isn't ended. `work_status` names what runs (`inBackground`). A server left listening doesn't hold it
  ([dev servers](dev-servers.md), `DevServers::agent_serving_commands`): that is meant to stay, as a detached one is.
  Its servers count once per command that started them (one `npm run dev` listening on two ports is one), and only
  commands beyond those hold the task (`background_tasks::awaited`): a build or a test run beside a dev server does,
  and a dev server alone lets the task end with the turn's last message; once only servers are left, the work counts as
  ended (`Actor::awaits_background`). What listens is read again at each such decision (a turn's end, a command's
  end, the idle stop), never kept: a server starts listening after the turn or stops before the command beside it.
  A thread whose task ended doesn't stay for what still runs. A long wait has the thread
  [compacted beside its work](context-and-memory/compact-beside-work.md).
- **Waiting for something outside**: [how a thread keeps its task open](work/waiting-outside.md).
- **The agent's own turn.** When the work ends, Claude begins a turn by itself (`taskType: turn`). With no turn of
  the thread's running it becomes one (`background_tasks.rs`, `AgentTurn::Own`): the thread shows working, its
  steps and approvals show as a turn's, and its end ends the task's round as a prompt's does, so its last message
  is the report when nothing else still runs. It may message other bots and threads like any turn, as many rounds into
  its chain as the turn before it (`Requests::start_own_turn`; that count is kept in memory only, so after a host
  restart it is the task's own, `Task::hops`). One that begins while a turn runs, or just as it ends (reported before
  the prompt's answer), joins it (`AgentTurn::Joined`): that turn ends once both have, and fails
  when the joined one failed (`joined_failure`, whichever ended first), the prompt's own error kept when it failed too.
  Codync's adapter puts why an own turn failed on its end (`error` on `async_task_state_update`), so a usage limit
  there moves a bot with fallbacks on: the next agent is asked to check what was left and report
  ([agent fallbacks](agent-fallback.md)).
- **Work that ends unheard.** Work that ends after the model's last request of a turn began (the end came after
  Claude Code's latest `system/status` `requesting`) is news the turn's last words were written without: Claude Code
  begins a turn of its own about it right after the `result`. Codync's adapter announces that turn before it answers
  the prompt (`Reader::take_unheard`, `Turn::owe_own` in `native/claude/session.rs`), so it joins the prompt's turn and
  its words, not a "still running, will report" line, are the report; an own turn that ends with such news unheard
  goes on the same way. If Claude Code doesn't begin it within 30 s (`own_turn_start`) it ends with nothing more
  said. Before this, the host took that line as the report and stopped the agent as its own turn began.
- **Its idle stop.** Nothing is idle-stopped while something in the list runs (`Actor::release_idle`), and once the
  last of it ends the idle stop counts from that end (`idle_from_now`), not from the thread's last turn. If the agent
  doesn't begin its own turn within a minute of that end (`own_turn_wait`, `tend_own_turn`), the host asks for the
  report (`settling`, `background_ended`); while the thread still seems to wait on its work then, the minute starts
  again. Limit: when the agent's processes or listening ports can't be read (`detected::serving_commands` counts that
  as no server), a command that left a server listening counts as one still at work until a later read succeeds or it
  ends. A thread that still reaches its idle stop with its task working is asked for its report (`settling`) when it
  waits on nothing: beside a server that listened only after its turn (`serving`; one its tests started it can wait
  for in that turn), or in no phase (`invalid`), a bug (`thread_phase_invalid` `found_by: idle`); one that waits on
  something else (a limit's reset, the network, a sign-in) stops as before.
- **A host restart** leaves the agent running in its shim while its task still works, the list with it, and the next
  host takes it over
  ([agents that outlive a host restart](../architecture/agent-shim.md)).
- **A stop.** The agent hears nothing of a stopped piece, so no turn of its own follows: when the stopped piece was
  the last that ran and no turn runs, the host asks the thread for its report (`settling`, `background_stopped`). Stopping the task while it waits between turns stops its agent and that work
  (`Actor::stop`).
- **Work Claude Code drops.** The adapter keeps what it reported running: a task Claude Code no longer lists in its
  `system/background_tasks_changed` (dropped without an end as its session went on, #774), and everything when its
  Claude Code process exits, ends `lost` (`TaskEnd::Lost`): the agent hears nothing of it, so the thread is asked for
  its report as for a stop (`background_stopped`). A foreground command or subagent
  (`is_backgrounded: false`) is reported only once it goes to the background. A paused one (its
  `task_updated` says `paused`, and it leaves the list) ends as stopped, not lost.
- **Its agent stops.** However it stops (it quits or crashes, or the host stops it: a cancel it ignored, a restart
  for a new model, a fallback; `Actor::kill_agent`), the list goes with it (`background_lost`): a turn the agent
  began by itself ends failed, and a task that waited between turns fails (`Failure::Agent`, "its agent stopped
  while its background work still ran").
- **Never loaded again under it.** `session/load` on a session the agent holds would stop Claude Code and the work with
  it, so a compaction leaves the session and its instructions as they are
  ([context](context-and-memory.md#instruction-snapshot-hostsrcchatcontextrs)). A reopen that does happen drops the replayed history but
  keeps the ends of background work in it, so nothing stays listed after it is gone.
- Analytics: `thread_background` (`agent`, `chat`, `kind`, `outcome`: started, completed, failed, stopped, `lost`, `reloaded`
  (listed work met a `session/load`; should stay at zero), `gave_up` (still ran after 4 hours); `other` for
  what a turn left running detached) and `thread_agent_turn` (`agent`, `afterEnd`: its task had already ended, a
  progress line taken as the report; `endedBy`: how that task ended, `done`, `stopped` or `failed_<failure>`).

### Phases and whose move it is

A working task's thread is always in one **phase** (`chat/work/phase.rs`, [plan](../plans/thread-lifecycle-and-mailbox.md)),
which says whose move it is (`next`). The host derives it each time it is read from the thread's runtime, the first
that holds: `settling` (saved on the task, `Task::settling`), `awaiting` (`user`: a card or a sign-in, runtime
`needsYou`; `chat`: its `send_message` to `coordinator` question waits for the bot's answer; `resend`: its turn waits for a usage limit's reset or
the network), `turn` (a turn or a compaction runs, or a message waits for one), `background` (work its turn left runs), then `awaiting`
with `bot`: a thread between turns waits for another bot's answer to its `send_message` to `bot:<id>`. The wire row
carries `phase`, `awaiting` and `next` (`thread` | `user` | `chat` | `otherBot` | `host`), additive; `work_status` too. Every client
shows it as the working task's line, between turns: **In the background**, **Needs you**, **Waiting for the chat's
answer**, **Waiting for another bot**, **Waiting to resend**, **Writing its report**; during a turn the activity, as before.

- **`settling`.** When nothing of a thread runs or waits and it hasn't reported, the host asks it for its report once,
  right then (`work::settle`, `prompts::settle`: the chat sees only that message, so it says everything again):
  a turn that ends normally with nothing to report (`no_text`), background work that ended with no turn of the
  agent's own after it (`background_ended`) or was stopped (`background_stopped`), detached work that ended
  (`detached_ended`), a [rewind](rewind.md) of the bot's chat that took back the question the thread asked
  (`question_taken_back`: it is told no answer comes and to go on without one), or [its idle
  stop](#background-work-its-agent-reports) (`serving`, `invalid`); not while the thread waits on a usage limit's
  reset or a sign-in (`held`). A routine run's turn with
  nothing to say is its `(pass)`, but one asked for its report and silent fails like any other. The turn that answers
  ends the task as usual; one that leaves work running instead returns it to `background` and clears the request; one that again says nothing fails it (`Failure::NoReport`, `failed`, with
  what it said along the way). A request not answered within 15 minutes while nothing of the thread runs or waits
  on someone (a turn, a card, a resend, a question: `phase::busy`; `SETTLE_DEADLINE_MS`,
  checked by the [watchdog](#watchdog) for every working task) fails it the same way. A turn that should give the report
  and hangs instead (no entry created or changed for 60 minutes, whatever tool call shows as running) is stopped by the
  host and fails its task the same way (`Cmd::StopHung`, `thread_settled` `hung`), unless something came since it was looked
  at; what the user wrote meanwhile stays. Only a running turn is timed
  (`phase::reporting`), from look to look (`Memory::hung`): a usage limit, the network, a card, an open question, a user's
  message that waits for its turn, the computer's sleep and a host restart all start the hour over. A host restart that adopts the
  thread idle asks again with a fresh deadline (`work::ask_again`); the hourly sweep leaves settling tasks to that
  deadline.
- **A report that only points back.** A report the host asked for (settling) under 200 characters after a longer
  progress message of the same round starts with that message (`with_progress`, `work_finished` `progressJoined`), so
  the chat never gets "see above". A report the thread's own turn gives unasked stays as it is. While asked, the
  thread keeps its agent and session for the request (`work::finished` returns true), as for background work.
- **No phase** on a working task is a bug: nothing would move it. The watchdog reports one found twice in a row, the
  sweep each one it fails as lost (`thread_phase_invalid`).
- Analytics: `thread_settled` (`action`: `asked`, `reported`, `no_report`, `ended`, `background`, `overdue`, `hung`; `why`;
  `agent`) and `thread_phase_invalid` (`agent`, `found_by`: `idle`, `watchdog`, `sweep`).

## Approvals

A thread's permission request becomes a card in **its bot's chat**, with `data.thread = {id, title}` (the thread bot's id,
its task's title), `data.task` (the task's id) and the bot as `data.author`, so `respondPermission` reaches the
thread's actor and a client can link the card to the task. The approval setting (the bot's `mode`, with Thread settings on
the threads' `threadMode` where set) is the bot's as it is now (`tasks::approval_of`, applied with computer use and Manage the team by `work::follow`): as the bot's row reads when
the thread is saved, and a change reaches every thread of the bot at once (`work::bot_changed`, from `Hub::update_bot`,
under the box's lock so a thread the dispatcher saves meanwhile isn't missed; an [older thread](#older-threads) as it
comes back, `archive::bring_back`; `align_threads` at host start for one the last process missed). A thread whose turn
runs switches its session's mode there and then (`Actor::mode_changed`: Claude Code applies it from its next tool call;
an agent that refuses, or doesn't answer within 10 s, is switched again before its next turn, and the agent is never
stopped for it); what Codync does with what still asks follows the new mode at once. Exceptions, on purpose: a thread the user
started with approvals of its own, or gave them since in its panel ([its
permissions](#a-threads-permissions-fast-mode-and-compaction)) (`Setup::approval`, on any of the thread's tasks: work that goes on there has none)
keeps them; a thread on another agent than the bot's (Thread settings, or a user's thread on another agent) keeps the
bot's mode as is, which that agent runs in its stand-in where it lacks it (`Modes::stand_in`: never freer than the
picked mode, [agent fallback](agent-fallback.md)), as Thread settings' threads always have. A waiting card stops only its thread; the chat goes on.

## Fallbacks and sign-in

A thread runs its bot's [fallback chain](agent-fallback.md) with the same actor code as the chat: when its agent runs
out of usage, is rate limited, signed out or won't start, the same turn goes on with the next agent. Rests are the
computer's, so the chat and every thread skip a resting login together.

- **The chain is the bot's** (its threads' own in [Thread settings](#thread-settings)), behind the thread's head ([a
  thread's model](#a-threads-model)). A thread takes it when it starts; a change reaches its threads at once
  (`work::bot_changed`, from `Hub::update_bot`), for their next agent, each keeping its head.
- **Every agent resting for a limit**: with *Resend when the limit resets* on, the task waits, needing the user, until
  the first rest ends, then its messages go out again in the same thread (`fallback::resend`). A turn the agent began
  by itself, about work it ran in the background, has no message: the host asks the thread to go on with it then
  (`work::go_on_request`, held to the level that turn was). A host restart keeps the thread and its wait
  (`work::restore`). Its row reads `wait:
  {kind: "limitReset", at}` (`dispatch::Wait::LimitReset`, also in the bot's `work_status`) and its transcript the
  notice with Cancel (`cancelResend {botId, taskId}` stops the task). Stopping the task otherwise lets the resend go too,
  and one whose task ended by then never goes out.
- **A new session on another agent hears the thread's own work.** When a thread falls back to a new session
  elsewhere, that agent is told the recap of the thread's own transcript, never the chat.
- **What the user must do is asked in the bot's chat** (`agent::bot::sign_in`). A thread's agent sign-in card goes to
  its bot's chat with `data.thread`, `data.task` and the bot as `data.author`, and `connectionRequest.botId` the bot's
  (the apps check it against the chat). The host keeps one card per login per thread (`data.thread.id`), apart from
  the chat's own; the thread's next task takes it over. The thread's own transcript gets one line, `Asked in the chat to sign in to <agent>.`. A failure
  that offers **Add a fallback** goes to the chat the same way; the transcript keeps the failure.
- **A card waits only on the bot's own login.** When a bot's own agent or login changes (its chat's model panel,
  `setChatModel`, or its settings, both through `Hub::update_bot`), the bot's pending sign-in cards for any other login
  are cancelled (`agent_sign_in::agent_changed`) and the messages they held go out again to the agent it runs on now;
  its fallbacks post their own when they need signing in. A new bot's
  check that ends after such a move posts nothing, and a turn of the bot's own agent cancels a *before your first
  message* card left on another login (`stale_sign_in_card`, #1118). A thread's cards (`data.thread`) are its own.
- **A task waits for the sign-in.** When no agent of the chain can take the turn and the card holds the task's
  message, the task doesn't fail: it stays working on its thread, reads `needsYou` with the activity
  `Needs <agent> sign-in`, and a needs-you alert goes to the bot's chat. Once that login is signed in, the held
  message goes out again to the same thread, however long it waited (`agent_sign_in::send_again` sends each held
  message to the chat it was written in; only the chat's own expire after a day), and the task goes on in its
  session. A message that went out again at once (a process older than the turn) keeps the task going too. A thread
  whose task was stopped or went back to the box gets nothing sent; its Stop ends the wait, and the thread.
- **A sign-in keeps the session.** A refused sign-in starts a new agent process before the next turn (the old one
  holds the old credentials), as it does for the chat: an agent that can reopen its session goes on in it
  (`restart_before_turn`), so a thread keeps its brief and what it did; one that can't starts a new session,
  told the conversation so far as after a move to another agent (`owe_recap`; a thread's own, never the chat).
  With no process left (it quit, or the new one couldn't start), the next turn starts one and reopens the session,
  as after any exit.
- **The usage gate looks past a resting agent.** The dispatcher's "near its usage limit" reads the agent a new thread
  would start on (`fallback::starting`: the first step that isn't resting), not only the bot's own.

### The usage guard

Near its agent's usage limit a bot that has **Slow down near usage limit** on runs one thread at a time, so its last
headroom isn't spent by several threads at once. It is off unless the user turns it on. Only a task that would start now (a seat free, or a thread the user started, which takes none) waits for usage;
one waiting for a seat reads as such (`next`, `behind`). What counts (`usage::above`):

- **Over the bot's percent** (`slowNearLimitPercent`, 75% unless the user moved it, 50 to 95 in steps of 5) of any plan window of the login the new thread would start on
  (`fallback::starting`, its login profile or the default login). The windows come from `hub.usage`: the agent's
  usage check every five minutes, and for Claude its status line and the ACP rate-limit event
  ([usage limits](usage-limits.md)). A note (today's tokens, a balance) is no window.
- **A model's own weekly window** (Claude's `seven_day_opus`, `seven_day_sonnet`, `seven_day_fable`) counts only for a
  bot whose model names that family: a full Opus week doesn't slow a bot on Sonnet, and a bot on the default model
  can't tell which one it runs on. Antigravity's limits split by family the same way (`antigravity_holds`): Gemini's
  (`five_hour`, `seven_day`) count for a Gemini model, the one Claude and GPT models share (`claude_*`) for those, a
  quota of its own (`argon`, a model's) for the model it names, and none for its default model.
- **Not knowing is not near.** No reading, a reading older than 30 minutes while the checks fail (`STALE_AFTER_MS`: as
  when the network or the API is unreachable; a failed check keeps the last numbers), and a window whose reset time
  has passed don't count. A reading no check contradicts holds however old: Copilot's reader reads every 30 minutes,
  and Claude's status line comes only with a turn.

**Slow down near usage limit** (`slowNearLimit`, per bot, off unless turned on, `updateBot`) is the switch, in the
bot's **Limits** section with its **Starts at** percent ([usage brakes](usage-limits.md#usage-brakes)): off, the
bot runs up to `maxThreads` near the limit too (`dispatch::capacity`'s `near_limit` is false). It is off by default
because a bot that stops starting threads for no reason the user can see reads as stuck; the user who wants the last
headroom kept turns it on. It was on by default at first (dev builds of 2.56.0): schema 15 turns it off on every bot,
since the store had written that default into each bot's config and can't tell it from a choice. It is per bot like
Threads at once: whether to spend the last headroom fast is a choice about that bot's work, and
two bots on the same agent may want it differently. Dreaming, the lead's check-ins and the watchdog's wake-up turns
(`watch.rs`, `Skip::NearLimit`) have their own brake, **Hold background work near usage limit**
(`limits.backgroundNearLimit`, `usage::background_waits`, off by default, 75% unless moved).

A task held by it reads `wait: {kind: "usage", agent: "<agent name>"}`; the apps show **Waiting: Claude Code usage near
limit** on its row with **Start anyway** and a way to the switch (**Slow down near usage limit** opens the bot's
Settings; the terminal UI's `S` and `U`), from a host that has the setting (an older one's cut-in has no Start
anyway). Start anyway is its own method, `workStartAnyway` (the user's alone, `steer::start_anyway`): it marks the task
`pastLimit`, which the guard lets start beside the thread that works, and moves it first; nothing ever gives way to it,
so a request that arrives after another app took the last seat leaves it waiting first for a seat rather than closing
a thread. A bot's own `steer_task now` is an ordinary cut-in: it is told why the task waits, and to tell the user. The row, the box lines and
`usage_guard` name the same agent (`dispatch::guarded_agent`: the one a new thread starts on). The bot's box lines name the reason and both ways out, so the
bot can tell the user. Analytics: `usage_guard` (`action` `held` once a task, kept as `usageHeld` on it, `started_anyway`), `bot_updated`'s
`slowNearLimit` and `slowNearLimitPercent`.

The apps show the `Work · <title>` line on the sign-in card and on the failure, and a needs-you row reads the card's ask
(`Needs <agent> sign-in`) and opens its thread, which shows the card, as for an approval or a resend waiting for a
limit's reset (which has no card in the chat: only its thread's notice and Cancel); a needs-you task without a thread
opens the chat at its card (`needs_you_opened`). When the turn left its agent signed
out and a fallback was signed out too, there are two cards: the row names (and a task without a thread opens) the one that holds the task's
message (`connectionRequest.entryIds`), whose sign-in is what sends the work again; an approval or choice newer than
it comes first, as what the running turn waits on. In the task's
[thread](#talking-to-a-thread) the sign-in card shows beside that transcript line as the chat shows it, and on the
terminal's thread page `C` signs in there as in the chat; the failure that offers
**Add a fallback** has no line there, since the transcript holds the failure itself.

## Thread settings

The bot's chat plans and hands work on; its threads may run on another agent, model or login, with fallbacks of their
own: a strong model in the chat and a cheaper or faster one for the work, or another vendor's. Bot settings → Agent →
**Thread settings** sets `threadAgent` (a fallback-shaped step; null: off, the threads run on the bot's own) and
`threadFallbacks` (`updateBot`; `threadAgent: null` turns it off, and the host then keeps no threads' chain), and
the threads' own **Permissions**, Standard / Fast and **Summarize long chats** in the threads' agent card, the same
controls as the chat's agent card (`threadMode`, `threadFastMode`, `threadCompaction`; none: the chat's, Fast mode only
on the chat's agent; cleared with Thread settings off). Turning it on in the apps starts the threads on the bot's own
agent, model, fallbacks, mode, Fast mode and compaction, for the user to change. A change in a thread's footer, or a
model picked there, writes through to them ([a thread's
model](#a-threads-model), [its permissions](#a-threads-permissions-fast-mode-and-compaction)).

- **`agent::fallback::threads`** is the bot as its threads run it: that agent, model, options and login, its chain,
  the threads' mode, Fast mode and compaction (else the chat's mode and compaction, and its Fast mode only on the same
  agent). Every thread starts from it,
  routine runs and other bots' requests too.
- **A change of the threads' agent leaves threads already started on theirs.** Turning Thread settings on or off, or
  picking another threads' agent, reaches new threads; running ones keep theirs, and their chain follows the one that
  starts there. The user can still move one thread to another agent or login from its model chip
  ([a thread's model](#a-threads-model)).
- **Both chains count**: the host validates the threads' chain as a bot's own (each login and model once), settles and protects its login profiles, reads usage for its agents and shows its rests (`resting`).
- `bot_updated` carries `advisorMode` and `threadAgent`, and `maxThreads` (the count, or `unlimited`) when it changes ([analytics](../reference/analytics-events.md)).

## Threads talking to each other

Two threads of one bot talk directly (`chat/work/peer.rs`), without the bot's chat in between: when one changed
something the other must follow, needs to agree on a conflict Codync told it about, or needs a fact the other has.
Their talk is a [conversation](conversations.md#who-talks-from-where) of the two threads (a group whose two
members are the threads, `kind` `thread_thread`), like a bot's with another bot. A thread's `chat` server has its own
two tools of these names (the chat's are unchanged):

- `work_status {}` → `{working, note}`: the other threads that are working now and that it may list, one a line:
  `<taskId> · <title> · <branch>` (no branch outside a worktree). An outside app's thread lists other threads only when
  its app has the `allThreads` scope, and sees another app's thread by id and app label only (no title). Ended work
  isn't listed and a thread has no `recall_task`: what earlier threads did is in the project's docs and the bot's
  memory, which keeps a thread's context small.
- `send_message({to:"thread:<taskId>", text})` → `{thread, note}`: sends a message to a **working** thread (a turn running,
  background work, or waiting on a card or the chat). One that waits to start, or is done, failed or
  stopped, refuses, and nothing is sent. Otherwise it is a question on the two threads' conversation
  (`team::tell_thread`), whose level holds the [round](conversations.md#rounds) it joins or opens:
  - **The thread told answers from its side session** there, `groupchat-<conversation>.<thread>`, built from the
    thread's own setup (its agent, mode and folder; still its bot's side row, `thread_of` the bot) and always a fork of
    the thread's own session (`fork.rs` takes the session to fork from the side's member, the thread). It hears the
    message as `<thread_message thread title app? level?>` (marked as data from an outside app when the sender is one),
    and its reply is the answer. The thread's own turn goes on untouched: nothing is posted to its session then, so
    nothing waits for its turn or stops it. Its side session has a thread's `chat` tools minus the box's and the
    thread's own talk (`mcp::ChatOf::ThreadSide`), no `routines`, and `send_message` to `bot:<id>` only to answer there.
  - **The teller waits for the answer** as for another bot's (`rounds::waits`; its row reads
    `awaiting: bot`) and goes on with it in its own session, as words (`<bot_reply>`, "… answered your message
    ("…")"). One whose task ended or was stopped meanwhile takes it nowhere else: neither the bot's chat nor anyone
    is told. When the thread told stops, gives way or ends first, the request is cancelled, so the teller hears no
    answer comes, and the thread's side sessions stop (`work::told_over`). A host restart asks an open one again, or has
    the side session's turn go on once ([restart](conversations/restart.md)).
  - **The thread told gets what its side session hands on** once the round is over: as words in its own session
    (`work::conclude`, `data.concluded`, its prompt a
    `<conclusion from level>`), kept with the task, read at its next step and never stopping its turn. A thread whose
    task ended takes none: the conclusion is dropped (`conclusion_lost` `why: home_ended`), so nothing reopens a task
    for it and nothing loops.
  - **Both transcripts show their conversation's [capsule](conversations.md#capsule)**, never the words: the thread told
    has a link row, which no turn takes (`conversation::capsules`), and the teller's the request's, which the answer joins,
    as for `send_message` to `bot:<id>`.
- Between the two threads of an [overlap notice](#overlap-notice) a conversation is one round at most, by prompt
  alone (no host block): `overlap: "opened"` marks the told thread's message to the earlier one, which hears it may
  answer (agree, or say what it does and why); `overlap: "answered"` marks the earlier thread's message back, which
  hears it answers with `(pass)`, and whatever is left the one that merges second resolves.
### Who talks to whom

Every working thread of one bot takes part, whoever started it: the bot's chat (`add_task`), the user, or an outside
app over [MCP](mcp-access.md) that picked this bot, or a routine's run. Not a plan thread (it only reads), another
bot's threads (a thread [asks another bot](#asking-another-bot), never one of its threads), and never
threads without a bot, which don't talk to each other at all (`peer::takes_part`; refused as `excluded`).

Each thread works at its domain level (`work::level::domain_on_owner`, combined with its turn's carried ceiling): an
app's thread at its app's row for the bot (and its own level), any local thread at Allow. Any working thread of the bot
can message any other (`send_message` to `thread:<taskId>`): the message carries the sender's level, which holds its round, and
the recipient's side session that answers it runs at that level and what the recipient acts as
(`conversation::level`), never the recipient's own session, which isn't held (refused `cant_hold` when the recipient's
agent has no mode that can hold that ceiling). Between two local threads this computer's own row of the
[access rules](codync-network.md#access-rules) joins that level, and at Read or Deny refuses the message (`local_rule`).
Names that cross are the ones each may see: the conversation's name, the conclusion's `from` and the answer's name
use `peer::seen_title`.
The levels and what runs at which:
[permissions](../architecture/permissions.md#who-talks-to-whom). These are
host checks, a boundary, not a brake: they can't be turned off. So the ceiling an app's thread
works under (`Ceilings`) doesn't hold a thread's own `send_message` to `thread:<taskId>` and `work_status` (`api::bots`).
No count caps a task's messages (the cap `threadMessages` went in 2.65.0): thread ⇄ thread is a conversation, and a
chain of them meets only the bot's **Limit conversation rounds** (off by default, `team::limit::rounds`), beside the
guidance in the side session's prompt. Analytics: `thread_messaged` (`fromApp`, `toApp`, `cant_hold`, `app_rule`, `local_rule`), `cross_domain_message`.

When to talk is in the prompts: the chat queues two tasks that will change the same code (`after`), or says in each
brief what the other is doing; a thread tells the others only when it changed something they must follow. Claude
Code's and Qwen Code's own messaging between sessions is closed to threads, as to every session of the bot's, unless
the user allows it in the bot's Limits (Claude Code's threads drop what other sessions send and have no `ListAgents`;
`SendMessage` stays for their own subagents), so talk between threads goes through `send_message` to `thread:<taskId>`, which the user
sees. Threads without a bot keep it. Why, and the sources: [thread communication](../design/thread-communication.md),
[the agent's own session messaging](bot-collaboration.md#the-agents-own-session-messaging).

### Overlap notice

On the [watchdog](#watchdog)'s beat, apart from its look (so git that is slow or never answers holds up nothing
else, and a check still running skips the next), the host tries to merge the worktrees of a bot's working threads two
by two (`work/overlap.rs`: `git merge-tree`, in memory, uncommitted changes to tracked files included; no model call). A
file is worth a word only when all of these hold:

- merging the two now conflicts in it;
- both threads changed it themselves (what a thread merged in from the project's branch, the one the worktrees'
  repository has checked out or that branch's upstream, doesn't count);
- it isn't one that conflicts all the time: a lockfile, a file `.gitattributes` marks `linguist-generated` or binary
  (`-diff`), or one it marks `-codync-notice` (a file every change appends to, such as release notes).

Every working thread of the bot is compared, as [above](#who-talks-to-whom): the bot's, the user's and an app's. A
thread working in the project's own folder, as the first one does side by side, counts too: its uncommitted changes
are its own (all of them, the user's own included, and not its commits there, which look like the project's).

Of any two overlapping threads, the one that started later is told (for an outside app's thread, the notice omits the
other thread's title unless the app may see it under `peer::sees_title`). Told once per file, as a quiet host message in its thread
(`<codync_note kind="overlap">`): which thread, which files, and that no answer is needed. Only when its change goes
the opposite way to the other's, not merely through the same lines (one splits a function the other folds back), does
it `send_message` to `thread:<taskId>` once, with what it does and why; otherwise the one that merges second resolves the conflict
([one round at most](#threads-talking-to-each-other)). It never stops a running
turn. Always on. New files git doesn't track yet are not seen: adding them to the snapshot would hash every untracked
file on each beat. A thread in a repository with no commit yet is left out (nothing to merge), and one whose worktree's
base commit is gone (the history rewritten, the commit collected) counts only its uncommitted changes as its own.
Analytics: `thread_overlap_noticed` (`crossLevel`), `thread_overlap_failed` (`stage`, `reason`; once per thread and
stage a host run), and `thread_messaged`'s `afterOverlap`.

### Asking another bot

A thread that works for its bot, for the user, for an outside app or for a routine can ask another of the user's bots
with `send_message` to `bot:<id>` (`thread_reply::may_ask`; a plan thread can't). Its instructions say to do it only when it can't go on
without what that bot knows, never to report progress. It reaches the bot, never one of its threads: the bot decides
what to pass on.

- The request runs in the [conversation of the two bots](bot-collaboration.md#how-a-message-runs), one for every thread
  of that bot, and names the thread: the bot asked is told its title, and the request's entry and the bots' link rows
  carry it (`data.fromThread`: `taskId`, `title`, `botId`, `app`, `toChat`).
- `send_message` to `bot:<id>` returns at once. The thread's task stays open until the answer (`awaiting: bot`), also over a host
  restart, and a routine's run still ends at its time limit.
- The answer goes to that thread alone, as another bot's words, at its next step or as its next turn; one that comes
  after its task ended reopens it. When the thread was stopped or is gone, the bot's chat takes the answer for the
  bot's own tasks and runs; for a thread the user or an app started it stays in the conversation
  (`run_replied`, `outcome: nowhere`).
- A thread whose agent has no mode careful enough for an answer's level is told that one came and that it can't read it,
  never the words, and stops waiting; the answer goes where a stopped thread's does.
- An outside app's thread asks as the app, under the app's rule for the bot it asks, in the app's own conversation with
  that bot; a held turn's request carries its level on
  ([who talks to whom](../architecture/permissions.md#who-talks-to-whom)).

## Asking and sharing from a thread

A thread on the bot's own work reaches the user through the bot's chat, as its approval card does. What it posts there
is the bot's (`data.author`), numbered with the chat's latest turn, and carries `data.thread = {id, title}` and
`data.task`, so a client shows the same `Work · <title>` line and can open the task
(`Actor::add_for_user`).

- **`request_decision`**: the choice card is posted in the bot's chat and the call returns at once, as everywhere
  ([choice cards](chat-messages.md#choice-cards)). The task reads `needsYou` while it is open, the alert (*needs you*)
  opens the bot's chat, and a press (`respondDecision`) goes to the thread (`work::card_actor`). The user's choice is
  recorded as their message in the chat, under the card, and reaches the thread as its next message (`from:
  decision`, quoting the question; `work::tell_choice`): at its next step, or, where its agent takes nothing mid-turn, once
  its turn ends, which the card says ([how an answer arrives](chat-messages.md#choice-cards)). A message the user
  writes in the thread while the card waits answers it too, in their own words (`Actor::try_decision_message`): every
  client sends words typed on a card shown in a thread (a plan thread's **Something else** row) to that thread
  (`send` with `taskId`, the desktop's and Android's `sendToThread`, iOS `send(_:to:)`), never to the card's own
  `botId`, which in a thread's transcript is the thread's id; a `send` naming a thread by its own id is refused and
  counted (`thread_message_misrouted`). The thread's page draws the card it waits on as its last row, under what the
  agent wrote after asking (`waitingCard`: the task's `card` from the bot's chat, else a plan thread's latest pending
  card of its own, never a removed or answered one; Android and iOS `waitingCard`, the terminal UI's
  `waiting_card`); an answered card stays where it came. A thread whose turn
  ends while its card is open waits for the choice (`Held::Choice`): its task isn't over, and goes on with it in the
  same session. A plan rests instead: its turn is over and its actor stopped, its waiting card alone keeps it at
  `needsYou` (`tasks::asks_user`), and a press works the plan again to take it (`work::reopen_for_answer`), as a
  message does.
- **`send_file`** (a voice note too): the file message is the bot's in the chat. The copy is kept in the bot's files,
  so it outlives the thread.
- **`publish_artifact`, `list_artifacts`**: the artifact is the bot's (its Library), and its card is in the chat.

A card that belongs to a thread, case by case:

| What happens | A chat's own card | A thread's card |
| --- | --- | --- |
| The user types a message | It answers the card (a `/command` ends it, `other_message`) | In the chat, nothing: the message is for the bot, so the card's text doesn't ask for a typed reply there. In the [thread](#talking-to-a-thread), it answers the card |
| Stop in the chat | Ends it (`stopped`) | Nothing: the chat's Stop is the chat's. Stopping the task (`stopWork`, the bot's `steer_task stop`) ends it |
| The task ends, gives way or gets a new brief | | Ends it (`task_ended`): its thread is closed |
| The turn ends | Nothing: the card stays open past it (the chat reads idle) | Nothing: the task waits for the choice, needing the user |
| The user answers | Their choice is their next message, a turn of its own | Their choice is the thread's next message |
| The bot asks again | In the same turn, refused (one question a turn); in a later one, ends the open card (`asked_again`) | The same, in the thread |
| Host restart | Ends it (`restart`) | The same |
| One at a time | One card per bot | One card per thread; two threads may each have one open in the chat |
| Alert | *needs you*, the bot's chat | The same, named for the bot |

A permission card holds its agent's call: it ends with its turn, and a typed message never touches it. A task waiting
on a card is never taken for lost by the hourly look: it needs the user.

### Answering a card for the user

Gone: the bot's chat no longer answers a thread's choice card for the user (`answer_thread`'s `forUser` went with
`answer_thread`, [conversations](conversations.md#other-hard-rules-on-agents-checked-again)). A thread's
card is answered by the user alone: a press, or what they write in the thread. When they tell the bot their answer
instead, the bot tells them the thread waits for their choice on its card; words passed on with `send_message` to `thread:<taskId>` don't
answer it, and its note says so.

## Other sources

**A thread the user starts** (`startThread {botId, text, setup?, attachments?}` → `{taskId}`, `sources::add_thread`;
`Source::User`): the user's first message is a task of the bot's box, named by its first line, that starts at once and
may get a worktree like the bot's own work. It is the user's, not the bot's queue: it takes no seat under
`maxThreads` and doesn't wait for the bot's own turn (only near the usage limit, on a bot that slows down there, does it wait, one thread at a time),
and the bot doesn't see it (its box summary, `work_status` and `recall_task` leave it out) or steer it (`steer_task`
and `send_message` to `thread:<taskId>` refuse it, `users`). A [plan thread](../plans/plan-threads.md#the-bots-chat-and-its-plan-threads) is
the exception: it is the user's too, but it opens from the bot's chat, so the bot sees and talks to it
(`Task::seen_by_bot`). Its thread opens with that message as the
user's own (no `from: "host"`), in a session that [begins as any thread's does](#how-a-threads-session-begins) and is
told it is a thread the user opened and who the bot is. It is the bot's own work for the user everywhere else: it takes
messages ([talking to a thread](#talking-to-a-thread)), can be steered, stopped and tried again, and on the wire it has
no `source`. **Its result takes no turn of the bot's**: the user reads it in the thread. Only a bot starts one (not a
group, not a thread), with at most 32,000 bytes. `hello` says `startThread: true` on a host that has the method.

**A plan thread** (`kind: plan`; `/plan <topic>` in the chat, or the user's yes to the
lead bot's `open_plan` card) is a thread the user starts that only reads and plans: no seat (on Details it lists under Threads, apart from the seated ones), its
a place in its group of the threads list before the group's other threads, under a small Plans label that folds (a chevron; kept per group on the device),
a plan kept in the host, and work that starts from it only on the user's yes, as the bot's work
([plan threads](../plans/plan-threads.md)). Rows carry `kind`, `planDoc`, `started`, `fromPlan`, `hold`, `startCard`, `planOpen` (a plan not started yet stays
open, in Threads, never done)
([wire](../plans/plan-threads.md#wire)); `hello.planThreads: true` on a host that has them.

**Its files** (`attachments`: upload ids, `hello.threadFiles`): the app uploads them to the bot first (`upload` without
`taskId`; without a bot, without `botId`, which puts them in the computer's box of threads without a bot), and the
task keeps their `{id, name, size}` (`Task::files`). As its thread starts (`dispatch::begin`), each is copied into
the thread's own uploads and the opening message carries them, as a message the user writes to a thread does. Files
alone start one too, named by the first file; an id that was never uploaded starts nothing.

`setup` is what the thread runs with in place of the bot's own (`tasks::Setup`, kept on the task and applied to its
thread bot's config, `Setup::over`): `cwd` (a full path to a folder that exists), `model` (`{id, options}`: a model
with its own settings, `id` null for the agent's default), `approval` (`{mode}`) and `loginProfile` (one
of the agent's login profiles, `""` its default login; left out, the bot's, or the default login of another
`backend`; a step of the bot's chain on that login leaves the thread's; anything else is refused as `unknown login
profile`; `hello.threadLogins: true` on a host that takes it). What it leaves out is the bot's; the bot's setup never changes, and its memory stays the bot's wherever the thread works. It is checked as a
bot's setup is (`hub::validate`), and one that can't be read starts nothing. A thread in another folder gets a
worktree there by the same rule as in the bot's.

A run of one of the bot's routines is a task in the bot's box (`sources.rs`), so the chat stays free while it works
and it waits for a free thread under `maxThreads` like anything else. Its task's `source` is `routine` with the
routine's id. Its session [begins as any thread's does](#how-a-threads-session-begins); it is told who the bot is and
the routine's own prompt, not a task's brief, and **its result takes no turn of the bot's**: when a thread takes it, the
run begins as it did in the chat (the latest instruction and progress note, the `Routine · <name>` line). Its last
message is posted in the chat as the bot's message, in the turn that line took, and the run's outcome is saved: the
alert, `(pass)`, the failure line, the retries after 1, 5 and 15 minutes and the Try again button are the routine's as
before ([routines](routines.md#execution)).
The routine's time limit stops its thread, its session's setup included (setup it cuts short ends the run as timed out,
as the limit mid-turn does, not as a start failure: `Outcome::start_failed`), and only while the run is what the
thread works on (a task that followed the run into its thread has no limit). The task's title is the routine's name.

Another bot's `send_message` to `bot:<id>` request is not a task: the recipient answers it in
[their conversation](bot-collaboration.md#how-a-message-runs). A task added from there is the bot's own, records that
conversation as its `group`, and reports (and asks its `send_message` to `coordinator` questions) back there. A box saved by a host that
made requests tasks keeps its other tasks; the request ones are skipped.

What such a turn could and couldn't do in the chat holds in its thread (`Actor::task_source`): `request_decision`,
`send_message` to `user` and `send_file` are refused with the same words (a run's artifact card goes into the bot's chat, as
from a run there); the `routines` tools work, as the bot (a run saves its progress and sets follow-ups); `send_message` to `bot:<id>`
works, as from any thread ([asking another bot](#asking-another-bot)). `add_task` is refused as in any thread.

What differs from the bot's own tasks:

- **Stop** cancels the run (`Stopped by user`, no failure line). **Drop** on a waiting one does the same.
- **Try again** runs the routine again: a new run (with the failed run's event when it kept
  one, else as `runRoutine` does) and a new task in the old one's place.
- **It never gives way** to a task that cuts in, and `steer_task replace` refuses it: started again it could
  act twice.
- **It never starts twice.** Cut off by a host restart with a thread that can't resume, or lost (the hourly look), a
  run ends `interrupted` at once and its routine's retry rules decide.
- A run whose routine was paused or deleted while it waited leaves the box.
- Stop in the chat doesn't cancel a routine's run that waits in the box: the box's Stop does.

### Threads without a bot

`startThread` without `botId` starts a thread that runs an agent on its own (`work::plain`): `setup.backend` names
the agent (refused without one: `a thread without a bot names its agent`), and the app sends the folder the user
picked, the approvals and the model with it. With no folder picked it works in **a folder of its own**,
`<data dir>/threads/<task id>/` (`plain::own_folder`), made as the task is added and versioned as a bot's own folder is
(`agent::versions`: a git repository of its own, saved before and after each turn), so threads without a bot no longer
share the home folder. It counts as the thread's own folder (`workspace::own_folder`), so it never gets a worktree,
and it goes with the task (when the user's [`threadKeepDays`](#older-threads) deletes it, as its transcript; or when
the user drops the task). An app sends no `cwd` for it only on a host that says `hello.threadFolders: true`;
an older host gets the home folder, as before. The task's wire row says `ownFolder: true` while its `folder` is that
folder (`tasks::row`, live and older threads alike), so every client names it **Own folder** (never its id) where
it shows where the thread works, and the Threads list gathers all such threads in one **Own folder** group under
Folders instead of one group per folder; copying the path still copies the real one. An older host sends no flag and
the path shows as before. Its task waits in the computer's **box of
threads without a bot**, a bot the host makes the first time one starts (`BotConfig::plain`, named `Agents`): always
hidden (`updateBot` can't show it, `createBot` can't make one), in the home folder, no connectors, skills, shared
memory or alerts, no ceiling on `maxThreads`, the harness's own memory kept. Apps that know it (`hello.threadsWithoutBot: true`)
keep it out of every list of bots and list its threads on the Threads page, under one **No bot** when grouped by bot (every computer's, `NO_BOT_GROUP`);
an app from before it lists it among the hidden bots. The reply names it (`{botId, taskId}`) and the task's wire row
carries `agent`, the agent it runs on.

**The last choice.** A new thread without a bot starts on what the user's last one on that computer started on: its
agent, login profile, model and its settings, and approvals (the folder is each thread's own). The host keeps it in kv
`plain.lastThread` (`plain::remember`), saved as the user adds such a thread (not an outside app over MCP), and
answers it with `lastPlainThread` (`{setup}`, null when there was none or its agent isn't installed now, its login is
signed out or gone, or the profile is no longer that agent's: `plain::last`, as `setThreadModel` checks an agent).
Each app's New thread page asks for it when No bot is picked on a computer and fills it in unless the user picked
already; with none, the app's own default (Claude Code where it's ready, else the first agent that is, on its first
login, asking in Auto mode). Where no agent has a login the phones offer no thread without a bot, and the desktop starts
it on the first agent it can run (`plainLogin`), whose thread says what is missing. A host before it doesn't know the call, and the app keeps its default. Threads with a bot start on the bot's
setup, as before. `work_added` says `lastChoice` for the user's thread without a bot.

Its thread is told nothing of Codync's (`plain` on the thread bot, copied from the box): no system prompt or
`<bot_profile>`, no MCP servers (its own tools only), no memory folders, no message ids, no `<user_message>` or `<codync_note>` tags on
the user's messages; the user's words reach the agent as written. Its approval and choice cards and sign-in go to
the box's chat, which the Threads page shows in the thread, as for any thread. Everything else is a thread the user
started: it takes messages, can be stopped, steered and tried again, and reports to no chat.

**Every bot's runs and requests are tasks**: a bot with **computer use** or **Manage the team** on takes them in its
box too, its threads having both under the computer lock and the team lock. The chat no longer runs a routine or
answers a request as a turn of its own. A run or a request an older host left running in the chat is settled at the
first start after the update: a run becomes a box run that lost its thread (`routines::from_the_chat`, then
`sources::settle_runs`: `interrupted`, retried or offered a retry by its routine's rules), its chat turn isn't
resumed and its session is let go; a request goes on or ends as the [move into
rounds](conversations/restart.md) says. Rooms keep their own path.

## Memory

A thread's writes to memory are its own turn's (`memory::turns`, keyed by the actor: the bot, or one of its threads),
credited to its bot and made in the thread's session, for the bot's own tasks, a routine's run and a request alike:

- **`edit_memory`** from a thread is a call of the thread's own `memory` server. A thread's turn is never the user's own
  turn in the bot's chat, not even one their message to the thread started, so it may add lines and never change or
  take one out, whatever the chat is doing meanwhile (before, it borrowed the chat's running turn, and could take a
  line out while the user's own turn ran there).
- **File tools and shell commands** in a thread are checked at the end of the thread's turn, as a chat turn's are: a
  change that may not stand (a line taken out) is put back, and the thread's session hears why. A line it added is
  recorded as the bot's.
- The thread's session knows what it wrote itself; the chat's hears of the change with its next message.

Its `search_history` reads its bot's chat and the thread's own messages as one history, newest first (`own_chats` in
`chat/memory/tools.rs`), so a thread whose session began again, or was compacted, can look up what it was told and what
it reported. Another thread's messages stay out: asked to read back from one, it answers `no message <id> in your chat`
(`memory_tool` `reason: unknown_message`; before 2.65.0 it answered that for the thread's own messages too).

## Where a thread works

A bot lives in its **own folder** (`cwd`, always `agent::workspace::path`: `~/.codync/bots/<id>/workspace`): its chat,
routine runs, group turns and calls start there, and it keeps its own files there, with versions. The user's folders
it sends work to are its **projects** (`BotConfig::projects`, `hub/projects.rs`): absolute paths of folders, each
once, the first its **default**. A new project must be a folder that exists; one saved before whose folder went
stays (an older app can't take it off). Groups, threads and the box of threads without a bot have none.

| Task from | Its thread's folder (`Task::folder`) |
| --- | --- |
| The bot (`add_task`) | `folder` if named, else the default project, else the bot's own folder |
| The user (`startThread`) | `setup.cwd` if picked, else the default project, else the bot's own folder |
| The user, without a bot | `setup.cwd` if picked, else [a folder of its own](#threads-without-a-bot) |
| A routine's run | The routine's `folder` if it has one, else the bot's own folder |
| A task that follows another (`after`) | That thread's folder or worktree |

The folder is fixed when the thread starts (a task that waited picks up the default project as it is then), and a
thread keeps it until its task ends. The bot is told its projects in its instructions (the Workspace paragraph:
code work in a project goes to a task with that folder, a project's files are read with explicit paths, its own
folder never changes), and a change to them reaches a running session as a profile update. Readers that mean "the
project" read the default project (`workspace::work_folder`: a thread's own folder for a thread): the terminal tab,
a call's `Folder` line, the team directory's `cwd` and `start_dev_server`'s base.

**Whatever sets `cwd` to another folder** (an older app's folder picker, a managing bot's `folder`, a client's
`createBot`) puts that folder first among the projects instead, and the bot stays home
(`projects::settle`, under `Hub::settle_config`): no `minApp` raise. An edit that leaves `cwd` as it was takes
nothing in.

**Moving bots home, once** (`hub/projects/migrate.rs`, at host start before the routines and actors are read, kv
`projects.migrated`): a bot whose `cwd` is a project gets `projects = [cwd] + its own` and `cwd` its own folder.
Before anything changes, every config and routine it rewrites goes to `<data dir>/backups/bot-projects-<ms>.json`
(logged). Per bot: its uploads move from `bots/<id>/uploads` into its own folder's `uploads` (`uploads::root`
follows `workspace::is_managed`; one already there stays), each routine without a folder is stamped with the old
`cwd` (so its runs keep working there, in a thread), the chat owes a recap of the session it leaves (as a folder move does: `owe_move`, read by
`carry_in`), its sessions are let go, and the config is saved last. A failure is logged and the host starts; the
next start finishes it. Groups, threads and the box of threads without a bot are left as they are; a working
thread keeps its folder until its task ends. The harness's own memory and the Memory screen's Claude Code section
now read the bot's own folder, not the project's.

## Worktrees

Two threads in one checkout, or a thread and the user, would write over each other's files. The bot's
**`worktreeMode`** (`off | sideBySide | always`, `sideBySide` unless set; it matters only where a thread's folder is
in a git repository) says when a thread of the bot's own work or the user's gets a git worktree of its own
(`worktree::beside`, `worktree.rs`): **side by side**, when another thread of the bot works now in the same checkout
(`worktree::top`: the folder with `.git` above the thread's folder, as `git rev-parse --show-toplevel` says; a
thread in a worktree is in a checkout of its own, so it doesn't count); **always**, every one, the first included,
so the user's checkout is never touched; **off**, never. A bot's [own folder](bot-workspaces.md#versions) never gets
one: it keeps all its work in one place, with its versions; nor does a thread without a bot's own folder.

A task may **name its place** (`add_task`'s `place`, `startThread`'s `setup.place`: `here` | `worktree`, kept in
the task's `setup`), which wins over the mode (`worktree::wanted`): `worktree` gets one even in Off mode (outside a
git repository it works in the folder, logged), `here` keeps the folder even in Always mode or beside another
thread. The rest holds whatever the task asks: a routine's run and a request never get one, a task that follows
another stays in that one's folder, and the bot's own folder never gets one.

- `~/.codync/worktrees/<bot id>/<task id>`, on a new branch `codync/<title in lowercase, dashes>` (`-2`, `-3`… when
  taken), from the commit the thread's folder is on. The thread's agent starts there (in the same place of the
  repository as its folder, when that is a folder inside it), is told so with its task, and starts from a
  brief. Uncommitted changes of the user's checkout aren't in it.
- Side by side, **the first thread in a checkout keeps it**; a routine's run and a request never get a worktree; a
  task that follows another (`after`) goes on in that thread's folder, worktree or not.
- It is made by the thread itself as its first turn starts. When git fails (no commit yet, git missing, the folder in
  the way, a checkout hook that fails) or the checkout lacks the thread's folder (git doesn't track it: ignored, or
  never added), the thread works in its folder itself, and the failure is logged. A worktree git made and
  the thread can't use is taken back at once, with its branch (`git worktree remove --force`, `git branch -D`):
  nothing has worked there.
- **When the task is over** and nothing waits to follow it (a task the hourly look or a host restart ended
  included): a worktree with nothing in `git status --porcelain --untracked-files=all` (untracked files count whatever
  the user's `status.showUntrackedFiles` says; a tracked file deleted, staged or not, is work), on
  its own branch, with that branch still at the commit it started from or merged into the repository's own checkout
  (`git merge-base --is-ancestor <tip> HEAD`), and not locked (`git worktree lock`), is removed, and the report says
  so. First what runs in it stops: the dev servers the host runs there ([dev servers](dev-servers.md)), and what
  the thread left running through its shell, a program that left the agent's tree included (a sandbox's host and
  app: `leftovers.rs`, SIGTERM, then SIGKILL after 5 s; never an agent, what an agent runs itself, a shell or a
  device every session shares). Then the folder is moved to `worktrees-trash` beside the worktrees (a rename, at
  once) and deleted there in the background with no time limit (a worktree holds hundreds of thousands of build
  files: `git worktree remove` under a time limit left half of one), then `git worktree prune` and `git branch -d`
  (not forced). One that can't be removed stays, and is counted (`worktree_remove_failed` with its `reason`). A
  worktree folder whose `.git` went (a removal cut short) goes the same way. Anything else that is still there is
  kept, with its branch, and the task's report to the chat names the branch and the folder, for the bot to tell the
  user and merge when asked; what its thread left running there through its shell stops when its task ends
  (`orphan_dev_servers_stopped`): only what has an agent above it, or left its tree there; the dev servers the host
  runs and what the user runs there (a terminal, an editor) stay. A task the user
  stopped is looked over once its thread's turn has ended; it reports nothing.
- **At host start** every kept worktree, and one whose look the last process didn't finish, is looked over again
  (`recheck`, from `pick_up`): one the user has merged since goes, with its branch. So does a worktree under
  `~/.codync/worktrees` that no task has as its own or works in any more (one inherited by a task that followed
  counts, though it is named after the earlier task; it goes once its last task left the box for the
  [archive](#older-threads), or its bot was deleted: `known`, `tidy_orphans`), once its commits are merged; one that isn't merged stays, as the user's work. What the last process left in `worktrees-trash` is deleted.
- **In the hourly look** at a box ([restart and cleanup](#restart-and-cleanup)) every kept worktree is looked over
  again the same way (`worktree::kept`, from `sweep`): one the user merged since goes, without a restart.
- A task that gave way, got a new brief or is tried again starts again in the worktree it had. While an ended
  task's worktree is being looked over (`Left::Settling`) or removed (`Left::Removing`) the task tried again waits; the
  look notes kept, removed or gone and runs the dispatcher again. A message to the task's thread while it is looked over
  takes the worktree back as in use, and it stays. Before the look touches the folder it claims it under the box's lock
  (`claim_removal`, `Removing`): from there a message moves the thread to its task's folder at once, though the old one
  may still be on disk (`Worktree::leaves`), and an actor still running from before moves at its next turn
  (`leave_gone_folder`, also when a worktree disappeared on disk). A host that stops halfway finishes the removal when it
  starts (`recheck`). If a reopened finished task still cannot start, it stays **Done** with its earlier result,
  reports the failed attempt on its own in plain words naming any missing folder, and counts `work_resume_failed`; work
  that did start again and failed mid-turn is still **Failed**.
- A thread in a worktree is told to commit and, by default, not merge, unless the project's own rules or the user
  say otherwise (a repository whose rules merge each change into a branch, say), and to say in its report what it merged; its task's prompt
  counts the steps the user's own instructions require as part of the work, and the report says which ran and which
  couldn't. By default it also leaves the worktree and its branch for Codync to remove once merged, unless those rules
  say otherwise. Whatever they say, it never merges in the main folder or moves the branch that folder has checked out:
  such a step waits for the user and the report names it as one that couldn't run. One whose folder is already
  gone when it is looked over (its thread followed a rule that deletes it, or the user did) is noted `Left::Gone`, with
  nothing left to show or look at again; held for a task that goes on in that thread (`after`), it is noted gone as
  its task ends (`worktree::gone_meanwhile`), so that report says so too. The task that goes on works in its folder,
  its agent started again there (`Actor::leave_gone_folder`) resuming the session where the agent can; a new session
  hears the earlier task's brief and report before the task (`work::went_on`), unless a fallback's recap of the
  conversation already told it.
- **Codync never merges, rebases, resets, forces or deletes a branch that has work on it**, and never touches a
  worktree it didn't make: what a box says is checked first (the folder is `~/.codync/worktrees/<id>/<id>`, the
  branch `codync/…`). Git runs with an argument list, never through a shell, each command for at most a minute.
- Dev servers, `send_file` and `publish_artifact` of a thread in a worktree start from the worktree.

### Filling a new worktree

A new worktree is a clean checkout: none of the main checkout's ignored files, none of the user's uncommitted
changes. Right after Codync makes one, before the thread's agent starts (`work/fill.rs`, from `worktree::enter`;
not for a worktree a task already had):

- **`.worktreeinclude`** at the top of the main checkout lists ignored files or folders to **copy** in (`.env`,
  `.env.local`, editor settings): one literal path a line, relative to the repository's top, `#` for a comment. A
  path that is absolute, leaves the repository, is missing, tracked or not ignored (`git check-ignore`, which also
  passes over tracked paths) is passed over, logged. In the Codync repository a post-checkout hook reads the same file
  first, as gitignore patterns, to clone build folders ([build cache](../guides/build-cache.md)); its lines start with
  `/`, so this filler, which reads each line literally, passes over them.
- **Shared folders**: per bot and project, the ignored folders to **link** into each new worktree (`node_modules`,
  `.cache`), so a thread doesn't fill them again: the bot's `sharedFolders`, `{<project path>: [<folder inside it>]}`,
  set with `updateBot` and kept to the bot's projects (a project taken off takes its list; a name must be a plain
  relative path, no `..`, kept without `./` or a trailing slash). Only the projects in the worktree's repository count, each at its place inside it. A link
  is a symlink on macOS and Linux and a folder link on Windows (it needs Developer Mode there). Each link is listed
  in the repository's `info/exclude` (`/node_modules`, no trailing slash, which a link wouldn't match), so git never
  shows it: a thread's `git add -A` can't commit it, and a merged link to the main checkout's own folder would
  replace that folder. The thread is told not to commit them.
- Nothing already in the worktree is replaced (a tracked folder of the same name stays as the commit has it). The
  user's uncommitted changes are never carried: the thread is told it started from the project's last commit, and so
  is the report. Each file or folder that can't be copied or linked is logged and counted (`worktree_fill_failed`,
  `stage: include | link`), never fatal.
- When the task is over, the links Codync made don't count as work: git passes over them in the look at
  `git status`, and each path `info/exclude` lists that is a link to the same path in the main checkout is removed (the
  link only) before the worktree is moved to `worktrees-trash`, so an untouched worktree still goes. The copied files are ignored, which git's removal allows.

## Outside the chat

What shows a bot away from its chat (the iPhone's Live Activity, Android's ongoing notification, both fed by
`push::live_activity_update`) reads the bot through `Hub::outside_runtime` (`work::outside`): it **needs you**
while the chat or one of its tasks waits on the user; it **works** while the chat works or its box holds anything
that isn't over (a task working or waiting, or one whose report the chat hasn't taken yet); otherwise it is the
chat's own status. An update goes out when that status changes (`Hub::outside_changed`: after the chat's or a
thread's status changed, and after each dispatcher pass), so an activity doesn't end when the chat's turn does while
tasks work, and ends once the box is empty and the chat idle. The push carries the status and the start time only,
as before: the line (`Needs you`, the chat's activity, `2 working · 3 waiting`) is each client's, from `bot.work`.
The same status is on the wire as `bot.outside = {status, startedAt}`, beside the chat's own `status`, for what a
client keeps up to date itself (the activity while the app runs, the tray, the island).
A task's end sends no alert of its own: its report is a turn of the bot's, whose reply alerts as any reply does.

## Notifications

Only a thread the user started notifies ([notification dots](../design/notification-dots.md)): a thread without a bot,
or one the user started with a bot (`Source::User`), and one an outside app started over MCP, which is the user's
(`external.rs`). Its `work[]` row carries `origin: "user"` and a `dot`
(`needsYou`, `failed` or `unread`, absent once seen), which its trailing status mark shows, and the Threads tab or rail
entry counts it; it alerts as a chat does (`push::notify`, the alert names the thread as `threadId`). A thread a bot
started (`add_task`, a routine's run) has `origin: "bot"`, no `dot` and no seen state, and
never alerts: its report reaches the user as the bot's message, and its cards are in the bot's chat, which alerts for
them. `markRead` with a thread bot's id marks a thread seen on every device (`work::mark_seen`): its messages up to the
thread bot's `read_rev`, how it ended through `Task::read_at`. A thread the user stops is seen as it stops. Code:
`chat/work/seen.rs`.

## Older threads

A box is read and written whole on every change, so a task leaves it a week after it ended (`KEEP_MS`, at host
start and once a day: `work::age`) for the **archive** (`work/archive.rs`, table `thread_archive`: bot, task, thread,
`endedAt`, the task's JSON). Its thread bot, once no task left in the box names it, is **parked** (table
`parked_threads`): out of `bots`, so the lists of threads every dispatcher pass and host start read stay short, with
its transcript, session (`session_id`, `read_rev`, put back as they were with the bot row), uploads and folder left
as they are. The tables are made beside the others (`Store::open`): nothing stored changes, so the schema stays. A
host from before kept tasks for `recall_task` in kv `work-past.<bot>`; they move into the archive once, at host start,
a thread a task in the box still names staying where it is. Most of their threads were already gone: those tasks are
only recalled, never listed.

- **Deleted after 30 days by default.** `threadKeepDays` (kv, per computer; `setThreadKeepDays {days}`, 0 or 7 to
  3650, `hello.threadKeepDays`, a `threadKeepDays {days}` event to connected apps) deletes a thread that many days
  after it last ended (`DEFAULT_DAYS`, 30, while the kv has no choice; every choice is stored, 0 "keep forever" and 30
  included, so a later default never overrides it; hosts before 2.57.3 stored "keep forever" as no key, so those got
  the default too): the archived task, its parked thread bot with its
  transcript (`Hub::delete_bot`), its own folder (a thread without a bot) and an untouched worktree. A thread that worked a later task stays with it. It runs at host
  start, once a day and as the choice changes. The `threadKeepDays` event goes out after the deletion, as the choice
  changes and whenever the daily look deleted some, and apps list their older threads again on every one, the same
  number or not. Writing to a thread reopens it and its clock starts again when it ends.
- **Listed.** `olderThreads {botId?, before?}` → `{threads, more}`: the ended threads of `botId`, else of every
  bot on the computer, that ended before `before` (the `endedAt` of the oldest one the app has paged; none for the
  newest), newest first, 30 a page, from the boxes and the archive; a page never splits threads that ended in the same
  millisecond (it takes them all), so the next one, before that `endedAt`, misses none. Each is a `work` row with `botId`; the newest overlap the bots' `work`, so an
  app keeps one row per bot and task. Apps list them at the end of Threads (the terminal: under Recent on a bot's
  Details page, with `botId`), loading the next page as the list scrolls to its end, on a host that sends
  `hello.threadKeepDays`. A row in a bot's chat that opens a thread (its question, a plan notice) looks for one past
  the bot's `work` here, page by page with `botId`, before it opens; a thread that is gone says *That thread is no
  longer here*. An ended thread that leaves its bot's `work` while the app is connected stays listed as it
  last read (desktop, iPhone, Android), without moving the next page's cursor. Every `hello` and `threadKeepDays`
  event lists them again from the first page, but the rows listed stay (marked stale) until that page replaces them,
  so the list doesn't shrink and grow back on a reconnect; the apps' mirrors keep the rows listed too, so a cold
  launch opens with them in place (`OlderThreadList.stale` on iOS, `OlderThreads.stale` on Android and the desktop).
- **Opened and written to** as any thread: `threadEntries` and `readUpload` read a parked thread, and `send`,
  `upload` (with `taskId`), `retryWork` and `dropWork` on an archived task first bring it back into its box with its
  thread bot (`archive::bring_back`, under the box's lock: the dispatcher never sees the thread without its task).
- **A deleted bot** takes its archive and parked threads with it.
- Analytics: `setting_changed` (`thread_keep_days`, `days`), `threads_deleted` (`count`, `days`, `default`: the user never chose),
  `older_threads_listed` (`count`, `more`, `first`); a failed archive is a host error.

## Wire

- Bot: `work: [task]`: every working task (oldest first), then the waiting in dispatch order, then the tasks ended
  in the last 24 hours (newest first, at most 20), and past those a thread the user started whose dot they haven't
  cleared, kept until they look and for a day after ([read state](../design/notification-dots.md#read-state)). Task: `{id, title, status, activity, thread, wait, cutIn,
  createdAt, startedAt, activeSince?, endedAt, result, talk, seat, origin, dot?, folder?, runsOn?, runsOnLogin?, model?, loginProfile?, pinned?, fallback?, source?, worktree?}`; `origin` `user` or `bot` and `dot` a thread the user started's [notification](#notifications); `model`
  `{id, options}` the model its thread runs on with its settings (`id` null: the agent's default), or the one it will
  start on, and `loginProfile` its agent's login, left out for the default one; while its thread runs on a fallback, that step's ([a thread's model](#a-threads-model)); `runsOn` the agent (backend id) its thread runs on now, else the one it ran on last: the fallback step it is on or ended on (as kept in `fallback.on.<thread>`), else the thread bot's own (`tasks::runs`); `pinned` a pick of its own heads its chain (offer **Follow the bot**); `fallback` while it runs on a fallback step: `{step, agent, loginProfile, model, head: {agent, loginProfile}, headRest, headBack}` ([agent fallback](agent-fallback.md#wire)); absent before a thread took it and on an older host; `runsOnLogin` only from an older host, whose `loginProfile` left a fallback out: the login profile of the fallback step it runs on, which the phones' **Usage** sheet reads before `loginProfile`. The desktop, iPhone and Android show its icon at the start of the thread's row on Threads (`runsOn`, else `agent`, else the bot's `backend`, none for the box of threads without a bot); the terminal shows no icons; `seat` whether it takes one of the bot's seats (a working task's thread, one waiting on the user too, [the dispatcher](#the-dispatcher); never a thread the user started), absent on an older host, where every live task takes one; `activity` is its thread's (`activeSince`: when what runs now began, the working line's clock), `thread` the thread bot that has or had it (null while it waits), `talk` whether the user may write to its [thread](#talking-to-a-thread) (any task, a routine's run too, whose thread bot is there), `folder` where its thread works (the worktree's folder for one in a worktree, else the folder its thread began in; absent before a thread took it, and once its worktree was removed with nothing in it), `wait`
  is `{kind: next | behind | after | usage, ahead?}` on a waiting task and null otherwise, `result` at most 280
  characters. `source` is `{kind: routine, id: <routine id>}`, and absent
  on a task the bot added, so a client that doesn't know it shows the row as before. `startedBy` is
  `{label, client, level}` on a thread an outside app started over MCP ([MCP access](mcp-access.md)), and absent
  otherwise. The desktop, iPhone and Android show "Started by <label> (MCP)" after the thread's status, and the terminal UI in its thread details. `group` is
  `{id, name}` on a task a member started from its chat in a group or a two-bot conversation (`Task::chat`, [starting work from a group](groups-and-replies.md#starting-work-from-a-group)), and absent
  otherwise; the apps show "From group <name>" the same way. `worktree` is
  `{branch, path}` while the task has a [worktree](#worktrees) that is still there, and absent otherwise.
  `background` is `[{id, kind: shell | workflow | monitor | other, name, activity?, startedAt}]` while its thread's
  agent [reports work running in the background](#background-work-its-agent-reports), and absent otherwise; the
  clients show its name and activity, not its kind. `pr` is `{number, url, state: open | draft | merged | closed,
  checks?: passing | failing | pending, review?: approved | changesRequested | reviewRequired}` while its thread is
  tied to a [pull request](#pull-requests), and absent otherwise (and on an older host). The bot's own `status` stays
  the chat's.
- Cards and messages a thread posts in the chat carry `data.thread = {id, title}` (the thread's id, the title of the
  task it works on) and `data.task` (the task's id, or null): permission cards,
  choice cards (`data.decision`), agent sign-in cards (`data.connectionRequest`, `kind: agent`), [folder trust](folder-trust.md) cards
  (`kind: folderTrust`), failure notices that
  offer **Add a fallback** (`data.addFallback`, without the `stopReason` of the thread's own), file messages
  (`data.files`) and artifact cards (`data.artifact`).
- Bot: `maxThreads`, set with `updateBot` (1 to `hello.maxThreadsLimit`, or `null` for Unlimited where `hello.unlimitedThreads`).
- Bot: `groupChats`: its [chats in groups](groups-and-replies.md), conversations included, that work now or wait on the user (a card in
  their group), oldest first, `[{group, status, activity, startedAt}]` (`status` `working` or `needsYou`;
  `chat::group::chats::working`, read from the runtimes, so a group chat's turn starting or ending re-sends the
  member, as any thread's does, and so does a group chat deleted mid-turn, in `Hub::delete_bot`). Absent on an older host: none.
- Bot: `threadAgent`, `threadFallbacks`, `threadMode`, `threadFastMode` and `threadCompaction` ([Thread
  settings](#thread-settings)), set with `updateBot`. Absent on an older host (the last three before `hello.threadOptions`).
- Task row: `permissions {mode, own?}`, `fastMode` and `compaction`; changed with `setThreadOptions` ([a thread's
  permissions](#a-threads-permissions-fast-mode-and-compaction)).
- Bot: `outside: {status, startedAt}`: how the bot stands [outside its chat](#outside-the-chat) (`idle`, `working`,
  `needsYou`, `failed`; `needsInput` and `error` before 2.57.0), where `status` is the chat's alone. Absent on an older host: `status` then.
- Bot: `projects` (strings, the first the default; `createBot` / `updateBot`, the whole list), and `projectGitRepos`
  (bools in the same order: which projects are in a git repository, where the worktree mode matters and a client
  shows it). `cwd` is always the bot's own folder (`managedWorkspace` true). `hello.projects: true` on a host that
  has them; absent on an older host.
- Bot: `worktreeMode` (`off | sideBySide | always`; `updateBot`). For older apps also `threadWorktrees` (true unless
  `off`; sending `true` turns `off` into `sideBySide` and keeps `always`, `false` sets `off`, and `worktreeMode` wins
  when both are sent) and `gitRepo` (the default project is in a git repository; false without projects).
- Bot: `gitInstalled`: whether the host can run git (`git::installed`: the answer of `git::program`, kept for the
  process and looked up again in the background at most every five minutes, so a snapshot never waits for it; true
  until the first look ends, which the host starts as it starts). Absent on an older host: read as installed. With
  `gitRepo` it gives the line under the folder in Settings: `Git repository`, `Not a git repository`, `Git isn't
  installed on this computer`. The manual's page for it: `/docs/working-folders` (`#without-git`).
- `threadEntry` events `{rev, thread, entry}` for a thread's transcript; none in the catch-up.
- Bot: `sharedFolders` (`{<project path>: [<folder>]}`, `updateBot`; [filling a new worktree](#filling-a-new-worktree)).
  `hello.worktreeFill: true` on a host that fills new worktrees.
- `hello.threadFolders: true`: a thread without a bot that names no `cwd` gets [a folder of its own](#threads-without-a-bot).
- `hello.threadKeepDays` (0: never, 30 until the user chooses), `setThreadKeepDays {days}`, the `threadKeepDays {days}` event and
  `olderThreads {botId?, before?}` → `{threads: [task + botId], more}`: [older threads](#older-threads).
- `startThread {botId?, text, attachments?, setup?: {backend?, loginProfile?, cwd?, place?, model?: {id, options}, approval?: {mode}}}` →
  `{botId, taskId}`: [a thread the user starts](#other-sources), without `botId` [without a bot](#threads-without-a-bot).
  `setup.place` (`here` | `worktree`, `hello.threadPlace: true`) is where it works in a git repository, over the
  bot's [worktree mode](#worktrees); an older host ignores it.
- `setThreadModel {botId, taskId, model: {id, options}, backend?, loginProfile?}` → `{agentChanged, loginChanged}`:
  [a thread's model](#a-threads-model) (`hello.threadModel: true`; `backend` with `hello.threadAgent: true`).
- `threadEntries {botId, threadId}` → `{thread: {id, title, status, startedAt, endedAt, start}, entries}` (newest 500):
  `threadId` is a task's `thread`; `title`, `status` and the times are of the task it works on, else the last it
  worked on. A user entry there is what the thread was told (`data.from: "host"`: a task, as its thread read it) or the
  user's own message to the thread (no `from`; `data.status` `queued`, `sent`, `cancelled` or `failed`, as in a chat).
- `send {botId, taskId, text, clientNonce?}` → `{entry, reopened, queued}`, `steer {botId, taskId, entryId}`,
  `unqueue {botId, taskId, entryId}`: [talking to a thread](#talking-to-a-thread).
- `refreshThreadPr {botId, threadId}` → `{pr}`: an app shows the thread, so its [pull request](#pull-requests) is
  looked up again (at most once a minute; within that, the answer is what was saved) and the answer is the thread's
  pull request as saved then (null: none). It also comes in the bot's `work[].pr`; an older thread, past `work`, shows
  the answer. An older host refuses the method, which the apps ignore.
- `workFirst {botId, taskId}`, `workCutIn {botId, taskId, insteadOf?}`, `workStartAnyway {botId, taskId}` (a host
  with `slowNearLimit`), `dropWork {botId, taskId}`,
  `stopWork {botId, taskId?}`, `retryWork {botId, taskId}`.

A thread's id is opaque: a client never tests its prefix.

## Pull requests

A thread's task knows the GitHub pull request its thread is tied to (`work::pull`, the task's `pull`, `work[].pr`):

- **Which one.** The candidates, best first: the newest pull request for its [worktree](#worktrees)'s branch while
  the worktree is there (an open or draft one first, else the most recently updated), so a thread with its own branch
  shows the pull request whose head that is; then the pull request links
  (`https://github.com/<owner>/<repo>/pull/<n>`) in the task's report, in its order; then those its thread announced,
  newest first: its messages and the output of a `gh pr create` it ran (its last 300 entries; not the user's
  messages, nor what its other tools read, ran or edited); four links at most; then the one it was tied to before.
  The first candidate `gh` finds wins; one it can't find (a link that doesn't resolve, a branch without one) is
  passed over for the next. A thread in the bot's folder on a shared branch is never looked up by that branch, so it
  never shows a release pull request that isn't its own.
- **How.** The host runs the user's own `gh` (`gh pr view <url>` or `gh pr list --head <branch> --state all`, with
  `--json`, in the worktree for a branch; no prompt, pager or update notice; stopped after 20 s), so its login is
  theirs and no token is stored. Without `gh` or signed out it stops at once; when no candidate is found and one of
  them failed (a repository that isn't on GitHub, any other failure), the task keeps what it had (none at first);
  `thread_pr_checked` says why.
- **When.** As each of the thread's turns ends (`work::finished`, every time: that turn may have just opened it), and while an app shows the
  thread (`refreshThreadPr` as it opens and every two minutes, the terminal UI's thread page too; at most once a minute
  per thread on the host). Only the newest look of a thread saves what it found, so a slow one never replaces a newer
  answer. A change is saved on the task, so it outlives a restart, and sent with the bot; an older thread's task (past
  the bot's `work`, in its box or the archive) is looked up and saved too: its open thread shows `refreshThreadPr`'s
  answer, and `olderThreads` lists the new state.
- **What it holds.** Its number and link, its state (`open`, `draft`, `merged`, `closed`), its checks all told (one
  failing fails them, else one still running keeps them pending, else passing; none without checks) and GitHub's
  review decision.
- **In the apps.** A pull request reads as its state's glyph alone, GitHub's Octicon for the state
  (git-pull-request, git-pull-request-draft, git-merge, git-pull-request-closed; MIT, see `NOTICE`) in GitHub's
  color for it (open green, merged purple, closed red, draft grey: `--pr-*` / `Palette.pull*`). The same paths are
  the desktop's `pull-glyphs.ts`, iOS `PullIcons.xcassets` and Android's `pull_*` drawables. The desktop shows it as
  a button after the thread's status in the window's bar; the iPhone and Android as a glass button before the header's
  capsule ([a thread's header](#a-threads-header));
  and every Threads row of a thread with one shows it before its mark. No number shows: on the desktop hovering the
  glyph says `#n · State` (then its checks), and its accessibility label names the number, state, checks and review.
  The terminal, which has no glyphs, adds `#n state ✓` to the thread's heading and `#n` before a row's time, the
  number in the state's color, and `p` opens it. A click or tap on the glyph opens the link in the browser
  (`link_opened`, `link: pull_request`), and the thread's row menu on Threads has **Open pull request** (the row's
  glyph is hidden from screen readers, which use the menu).

## A thread's header

The phones' thread page takes its top right from Claude's app: after the [pull request](#pull-requests), one glass
capsule holds what a tap reaches, chosen by how the thread stands (`ThreadChatView`, Android `ThreadChat`).

- **Try again** (`arrow.clockwise`), only on a thread that failed or was stopped (`quickAction`): it is the one
  action nothing else on the page offers. Stop stays the composer's (or the read-only line's), the model its chip,
  the folder path its where line, and the pull request its glyph, so nothing shows twice.
- **The usage ring**: how much of its plan the account the thread runs on has used, the percent inside. The host
  picks the window and sends it as `work[].plan` `{id, label, percent, level, resetsAt?, outOfDate?}`
  (`usage::ring`, `work::plan_ring`): of the windows that hold the thread back (`for_model`: a model's own week only
  for that model, Antigravity's limits only for their family; notes and windows that reset since left out) on the login it runs on (its login profile, on a
  fallback that fallback's login), the **weekly** one (Claude's `seven_day`, Codex's week-long window, `weekly`), unless
  another window is past 75% (`usage::ring`'s `NEAR_PERCENT`, a look, not a brake) and fuller than the week, which is then what will
  stop the thread first (a full 5-hour window shows over a calm week); an agent without a weekly window shows its
  fullest. Weekly first because it is the window Claude's apps lead with, and it moves slowly enough to read at a
  glance; the 5-hour window shows only once it matters. `level` sets the color: `low` ink (`Palette.text`), `near`
  amber (`Palette.attention`) past 75%, the guard's line, and `exhausted` coral (`dotFailed`, #C4503E / #E07A66) only at
  100%. `outOfDate` (the agent's checks fail since that reading, the Usage tab's **Out of date**) greys the ring and
  dashes its track. No reading of that login's plan (an agent Codync doesn't read, a custom one, an older host), or an
  agent whose usage the user turned off in the Usage tab (still read for the guard, but shown nowhere): no ring, and
  with it no Usage sheet or tooltip, so the phones and the desktop show such a thread's context nowhere (the terminal
  still says it in the heading). An older thread's row (`olderThreads`, paged once and kept by the apps) carries no
  ring, since no reading could move it; it shows one again once it works again, back in its bot's `work`. The rows
  follow the readings: when one lands (`Hub::update_usage`), and on each poll
  (a window that resets drops out with no new reading), each bot one of whose rows' ring now reads otherwise sends its
  `work` again (`plan_ring::resend_moved`, from the rings its `work` last carried, compared under the usage lock with the rings a bot's last broadcast `work` carried, which `Hub::emit_bot` notes under that same lock, sending again if a reading landed meanwhile, `plan_ring::broadcast`; a read that sends nothing, such as an API answer, notes only whose plan each row reads);
  a reading that moves no whole percent sends nothing, and a deleted bot's rings go with its box. A tap opens **Usage** (`screen_viewed`, `screen: thread_usage`): every window of
  that plan (5-hour, weekly, a model's own week) with how much is used and when it resets, in the ring's colors, as the
  computer reads them for the Usage tab ([usage limits](usage-limits.md); **Out of date** under them when the computer
  couldn't refresh them); then **Context**, how full the thread's conversation is (`88% full`, `176k of 200k tokens`):
  each ACP `usage_update` (`used`, `size`) of the thread's session is kept per thread (`work::context_use`, kv
  `thread.context.<thread>`) and sent as `work[].context` `{used, size}` when its whole percent or its window changes; a
  new session forgets it (`Actor::set_session`, and `owe_switch` for an idle thread moved to an agent that can't reopen
  its session), and so does deleting the thread; Claude Code and Codex report it, the fixture agent's
  `CONTEXT:<used>/<size>` too; and, while a task of the bot waits for usage (`wait: usage`), "Running one thread at a
  time: near the usage limit". The switch that turns that hold off is the usage guard's own setting, not this sheet's.
- **⋯**, the system menu with line icons and dividers (iOS `ThreadMenu`, Android `threadMenuItems`, the same builder
  as the Threads row's long press): Rename and Details (the bot's; none without a bot); Stop, First, Cut in or Try
  again as its box allows; Copy title, and where it works (its worktree's branch, else its folder) over Copy path,
  a tap copying the full path; Drop. **Rename** (`renameWork {botId, taskId, title}`,
  `hello.renameThreads`) names the bot's own work, the user's threads and a routine's run, in one line of at most 80
  characters. A host before 2.63.0 refuses a routine's run and another bot's request (`read_only`), so every client
  offers it on a routine's run only where the host says `hello.routineRunsTalk` too, and never on a request
  (`canRename`). Event: `thread_renamed` (`outcome`, `length`, when failed `error`: `empty`, `too_long`,
  `read_only`, `other`). The Threads row's long press has
  Rename too (a waiting task has no page yet). An older thread, past the day its bot's `work` carries, gets no row
  from sync: each client names it in its paged older threads itself once the computer saved it (`retitle`).

The desktop shows the same ring after the pull request at the end of the thread's status (`UsageRing`), on hover its
window (`Weekly · 42% used`) and then the thread's context; a click opens **Usage** (`ThreadUsage`, a `Sheet`,
`screen_viewed` `thread_usage`), the phones' sheet part for part: the same header, the plan's card with its windows'
ticks in the ring's colors and when each resets, **Out of date** under it, the **Context** card, and the
one-thread-at-a-time line. The
status reads in two parts, as at the phones' top right: what the thread is (its mark, status, time, who started it,
its group) leads, and what a click reaches (its pull request, the ring, a plan thread's `v8` button) ends it. In the
window's bar both follow the title at the bar's right; as a tab of a bot's panel the status row spans the tab, its
state on the left and those buttons on the right. A narrow window's bar first cuts who started it and its group, then
hides them (the title's tooltip has both), then cuts the title. It keeps its thread actions in the Threads row's menu
(`threadMenuItems`, Rename included where the phones offer it) and the panel. The terminal adds `Weekly 42% used` (the window named as the apps name it,
`Session` for the 5-hour one; amber near the limit, coral used up, grey with `(out of date)` after a stale one) and then
`Context 88% full` to the thread's heading, and `R` on the thread page renames it (where the phones offer Rename; an older thread on the
bot's Details page too, its paged row taking the new name).

## Stored data from before the rename

Until host schema 9 a task was called an item and a thread a task, in the database as on the wire. The wire has no
aliases: the host sends and takes only the new names. What it had stored is read as follows.

- **Bot config**: schema 9 (`migrate_9` in `store/schema.rs`) renames `taskOf`, `maxAgents` and `taskWorktrees` to
  `threadOf`, `maxThreads` and `threadWorktrees` in each stored `bots.config`, once at startup. After that nothing
  reads the old names, not even `updateBot`. Schema 14 (`worktree_modes`) turns a stored `threadWorktrees` into
  `worktreeMode` (`false`: `off`, `true`: `sideBySide`); only the wire keeps the bool, for older apps.
- **The box** (kv `work.<bot>`): a task's `thread` also reads `task`, and a kept report's `task` also reads `item`
  (`work/tasks.rs`, `Report` in `work/mod.rs`); the box is saved under the new names at its next change.
- **Entries a thread put in its bot's chat**: schema 9 (`migrate_9` in `store/schema.rs`) rewrites each stored entry
  whose `data.task` is an object: that object becomes `data.thread`, `data.item` becomes `data.task`, and `data.item`
  is removed. Revs stay as they were; `hello.schema` is 9, so a client that keeps a synced copy fetches the
  conversation again.
- **Thread ids**: a new thread is `thread-<uuid>`. A thread started before the update keeps its id `task-<uuid>`
  (`store::is_side_id` knows both), since its transcript, session and cards are keyed by it; it goes when its task
  is deleted ([older threads](#older-threads): as the computer's `threadKeepDays` says, 30 days after it last ended by default).

## In the apps

The capsule, the bot's Details (Threads, Event box, Later, Routines, Dev servers, Recent), `Threads at once` in its
Settings and cutting in are specified in [the event box](../plans/event-box.md#in-the-apps) (stage 2). The sheet of every bot's work, the rows' source marks, the `Work · <title>` line on what a thread posts, the worktree setting (now **Worktree mode**, [where a thread works](#where-a-thread-works)) and what follows `bot.outside` are in [as built, clients](../plans/event-box.md#as-built-clients-stages-3-to-8). A task's thread view, the where line on a row and in the thread's header, and the git state in Settings are in [stage 11, as built on the terminal](../plans/event-box.md#as-built-host-and-terminal-stage-11) and [on iPhone, Android and desktop](../plans/event-box.md#as-built-iphone-android-and-desktop-stage-11). A client reads `bot.work` and `bot.maxThreads`; both are
absent on an older host, where the feature doesn't show.

**Outside the limit.** The Details' **Threads** card lists first the live tasks that take a seat (`work[].seat`, the
host's one rule: `Source::seated`, everything but a thread an outside app started; a client that gets no
`seat` counts every live task) and the free seats. A small gap below, under the same heading and with no title or
rule of its own (the desktop and phones draw a second card with a **dashed** outline, what runs there not being
counted, the heading's own card being the dashed one when there are no seats to list; the terminal a blank line), come what works beside the seats: the live tasks with `seat: false`, needs-you first, then the open plans
(`planOpen`, a plan whose turn ended with no work started from it, its line **Planning**, never under Recent), as the
seated rows (same actions, the row opens its thread or its card), then the bot's `groupChats`, each the group's
name, what it does (else *Replying in the group*; *Needs you* while a card waits) and its time, opening the group's
chat. A conversation's side at work (with another bot, or with one of the bot's own threads: `<bot> ⇄ <task>`, beside that
thread's own row) is one of them, its symbol labelled *Conversation*, and opens the conversation. Each of these rows ends with an icon-only info button (`info.circle`, label *Outside the thread limit*; the
terminal a dimmed marker at the row's end) whose popover says it takes none of the bot's seats under Threads at once.
The heading's count stays the seats (`2 / 3`). Threads shows while any task is live or waits and it has a row (a
thread of either kind or a free seat). An older host (before 2.55.0) lends the seat of a thread of the bot's own that
asks the user (`seat: false` while it asks), so on it that thread moves to the second group while its card waits. The
split is each client's work sections (`workSections` on the desktop, `WorkSections` in CodyncKit and Android's core,
`Sections` in the terminal); Return on a group chat's row in the terminal opens the group. Plan threads
([plan threads](../plans/plan-threads.md)) take no seat (`seat: false`), so they land here with no change in the
apps. A thread opens over or beside where the user is, never on the Threads page
([threads open beside the user](../design/ui-conventions.md#threads-open-beside-the-user)). Opening such a row counts `outside_thread_opened` (`kind`: `thread` or `reply`;
[analytics events](../reference/analytics-events.md)).

### Whose words a thread got

What a thread and its bot, two threads, or a thread and another bot say to each other is in their conversation. The chat
and the thread each show its [capsule](conversations.md#capsule), never the words: what the bot told the thread, the
brief of a task its own chat handed out included (`exchange::incoming`), and every answer the thread got to its own
`send_message` (`tell::pass_on`). What the thread's agent reads doesn't change.
An answer that failed is the capsule's **Failed**; one that was cancelled is **Stopped** (quiet, not red); why is in the
conversation. One that waits for the thread's next step shows as it will once read.

A message the user didn't type and that no conversation has is a quote in the thread's transcript, and so is what an
outside app writes into the thread it started, which [their conversation](conversations.md#an-outside-party-and-a-thread)
has too. One small line is over it, the same words on every client (`toldLine`: desktop `shared/threads.ts`, CodyncKit
`ThreadTold.swift`, Android core `ThreadTold.kt`, TUI `view/thread.rs`):

- **Who**: **From thread …** (`fromThread`) and **From <app>'s thread …** (`fromThread.app`), only on what was stored
  before 2.65.0 (what one thread tells another is their capsule now), **From <app>** (an outside app's own message,
  `mcp`), **From the chat** (`relay`: what the bot passed on to a task its own chat didn't hand out: one from a group
  or another conversation, one the user or an app started, a routine's run), **From another bot or thread**
  (`botReply`: an answer whose conversation was deleted, one stored before 2.65.0, without its question's id, or the
  host's word that none can come). Where the host hides the title (`titleHidden`) only the app shows, or **From
  another thread**. The host's own words (a new brief) have no line.
- **Held to <level> for this turn**, only when the host says the turn was lowered (`held`: `ask`, `auto`); a client never
  works it out from `level`. Where the line doesn't fit, this half goes under it, whole.
- **Queued**, **Failed to send** or **Not sent — stopped** while the thread hasn't read it. It waits in the transcript,
  not in the user's queue over the composer, and can't be rewound to.

A held turn's cards have no **Always allow**: the host leaves it out, and the clients draw the options it sends.

## Restart and cleanup

At host start (`work::restore`): tasks ended over 7 days ago leave the box for the [archive](#older-threads), their
thread bots parked, and the archive drops what the user's `threadKeepDays` no longer keeps; a working task whose thread's turn was cut
off and can be resumed (`agent::bot::resumable`: a restart mark under an hour old, or any age while its agent still
works on it in a shim) stays working, and its thread's actor resumes the turn, or on macOS and Linux takes over the
turn its agent kept working on through the restart, with no resume prompt, or the idle agent the last host left
running with the background work the task waits on ([agents that outlive a host
restart](../architecture/agent-shim.md)); one whose thread can't goes back to waiting once, as a task that was cut in on, and fails with
a report the second time. An ended task's undelivered report is sent again: to the bot, or, for a routine's run,
as its message in the chat (posted once, by its entry id) and its saved outcome. A run the box no longer holds is
queued again if it waited, and ends `interrupted` if it ran. Thread bots whose bot is gone, or that no
task names, are deleted. Deleting a bot deletes its box and its threads, and cancels the requests it hadn't answered.

The hourly look (`work/sweep.rs`) catches what no event said. After every dispatcher pass that leaves waiting or
working tasks, or a kept [worktree](#worktrees), in a box, one timer per bot is set for an hour later (reset by the
next pass, none for an empty box). It also looks each kept worktree over again.
When it fires, the host takes a dispatcher pass again, and a working task whose thread runs no turn (its actor is
gone or idle, and nothing is about to resume) follows the restart rule: back to waiting once, then failed with a
report (`work_finished` `error: lost`). A turn that runs is never touched, however long and quiet (the
[watchdog](#watchdog) asks the bot to look at one that seems stuck). The look is host code only: no agent is woken
unless a task was lost. A task it finds ready to start was missed by the pass that should have started it, a bug:
`work_started_late` counts them.

## Watchdog

Every 5 minutes (`work/watch.rs`: one host-wide timer, started by `work::restore`), host code reads the running turn
of each thread that works on one of a bot's own tasks: its newest 50 entries since the turn began (its runtime's
`startedAt`), and its cards in the bot's chat (`Store::open_cards`). A routine's run
isn't watched: its result has an owner other than the bot's chat. What it flags:

- **looping**: the turn's last 6 tool calls are one call with one result: the same title, output, diffs and
  locations (a title can leave the arguments out: an MCP tool's is its name). Calls with no title of their own
  (`Tool`) never loop, nor does a call run again whose output changes each time (a timing, a temporary path).
- **failing**: its last 5 tool calls ended `failed`.
- **quiet**: no entry of the turn was created or changed for 60 minutes, while no tool call is `pending` or
  `in_progress` (a long build isn't stuck). The hour counts from when the computer last woke, if that is later: a
  look that comes long after the one before means the computer slept.
- **card**: an approval or choice card of the thread has waited on the user for 2 hours. The user gets one reminder
  per card: the needs-you alert (`AlertKind::NeedsInput`, opening the bot's chat; none when the bot's alerts are off).

On the same beat, apart from the look, the host compares the worktrees of a bot's working threads for conflicts: the
[overlap notice](#overlap-notice).

Only a thread in the `turn` [phase](#phases-and-whose-move-it-is) is looked at so: one whose work runs in the
background (a build, CI, a workflow, however long) or that waits on someone (a card, a sign-in, its bot's answer, a
resend) is never flagged, nor is one between turns. The same look holds every working task (any source) whose report
the host asked for to its 15-minute deadline (`hold_to_phase`, `work::overdue`), stops a report turn that hangs
(`Cmd::StopHung`) and reports one in no phase found twice
in a row (`thread_phase_invalid`, `found_by: watchdog`).

This is what makes a follow-up on a task needless: the bot hears of a stuck one without asking. A tool call that
hangs (`pending` or `in_progress` for good) isn't flagged: the turn has a call running, so it is never quiet. Only in
a turn the host asked for the report does it end the turn, after an hour: that turn has no long work of its own to do.

**The wake-up.** On `looping`, `failing` or `quiet` the bot gets a host turn in its own chat (`Cmd::Watchdog`,
`HostTurn::Watchdog`), queued behind the user's messages as a report is: a `<watchdog task="<id>">` saying `Task "<title>" (<id>)
looks stuck: <the repeated call, the failed calls' titles, or the minutes without a step>`, asking it to look
(`work_status`, `recall_task`) and do one thing: `send_message` to `thread:<taskId>` what to change, `steer_task` it (stop, or replace the
brief), or reply `(pass)` if it is fine. A task that ended or left that thread before the turn comes drops it.
`(pass)` leaves nothing in the chat and alerts no one; another answer alerts like a reply. A task the turn adds
carries the stuck task's hops on, as a report's turn does. A host restart doesn't resume it; the next look asks again.

**Limits.** A thread wakes its bot at most once a look, every 5 minutes; with the bot's **Space out watchdog
wake-ups** on (`limits.watchdogWakes`, off by default, 60 minutes unless moved, 15 to 240:
[usage brakes](usage-limits.md#usage-brakes)), at most once in that many minutes (`watch::held`, `Skip::Cooldown`;
kept in memory, so a host restart forgets it). No wake while the chat's own agent rests (`agent::fallback::rest`,
its login) or, with **Hold background work near usage limit** on, is past its percent (`usage::background_waits`);
the next look tries again. A Stop in the chat drops a wake-up
that waits there, and a newer one for the same thread takes the place of one still waiting (the chat was busy for
over an hour).

**The host itself** (`host/src/watchdog.rs`). Under the service (`service::started_by_service`), a beat goes through
the runtime and the hub's emit lock every 10 seconds, and an OS thread outside the runtime looks every 30. The beat
tries the lock on the runtime itself and needs no thread of its own: one that asked the blocking pool for a thread
panicked when the OS couldn't start one (Windows), and the beat it took with it had the host restarted. No beat for
5 minutes (every worker blocked, a lock never freed) logs, writes `watchdog.restart` in the data folder and aborts
the process; the service starts it again (launchd `KeepAlive`, systemd `Restart=always`, `codync-hostw` on Windows),
whose start reports `host_restarted_stuck` and keeps the time as `watchdog.last`. A stall within 30 minutes of that
restart only logs, so a hang that returns at start can't restart the host, and resume its turns, every few minutes.
A beat that came 5 seconds or more after it was due is a host that can't keep up with its bots: logged and counted
once per run (`host_fell_behind`), never restarted. On Windows, whose clock runs on while the computer sleeps, only the
wait for the emit lock counts, not blocked workers.
A nap of the thread that runs long by the wall clock means the computer slept: the wait starts over.
`CODYNC_WATCHDOG_STALL_SECS` sets the stall and turns the watchdog on outside the service; a debug build with
`CODYNC_WATCHDOG_TEST_HANG` stops beating (`watchdog_e2e`).

**Analytics.** `watchdog_flagged`: `signal` (`looping`, `failing`, `quiet`, `card`), `action` (`woke`,
`reminded`, `skipped`) and, when skipped, `reason` (`cooldown`: the watchdog limit, `rests`, `near_limit`: the background brake); a skip is counted once
per thread and reason in a row. Never a title or text. The bot's turn is `turn_finished` `source: watchdog`.
`CODYNC_WORK_WATCH_SECS` sets the period for the end-to-end test (`work_e2e`), `CODYNC_WORK_HUNG_SECS` how long a
report turn may hang.

## Limits of this version

- A thread never changes or takes out a line of memory, the bot's own tasks included, also in a turn the user's
  message to the thread started. What the user asks the bot to forget, the bot does in the chat.
- A thread takes text, files, its bot's skills and its agent's commands, but no quoted message, voice or Codync's
  own commands (`/side`, `/new`, `/plan`: [in a thread](marketplace.md#commands)). A message sent right as a host
  restart comes is marked failed and has to be sent again.
- A waiting message's files stay with the thread a task leaves (it gave way, or got a new brief): the task starts
  again with the message's words and the names of its files, not the files.
- A turn that ended with a message of the user's still waiting reports nothing of its own: its last message stays
  in the transcript, and the report is the last turn's.
- No subagent rows. A workflow shows its name and its latest activity, not its phases and agents.
- Background work an agent reports needs Claude's adapter (`async_task_*`), or Codex's on Windows; other agents' is only
  what [background work left running](#background-work-left-running) sees. OpenCode's background subagents run inside
  its engine (`opencode serve`), which that check counts as the agent's own (#515), so a task never waits on them:
  only the prompts (`task_prompt`, `request_prompt`) ask the thread to wait for them, and a result it tries to send
  after a request's reply is refused (#725, [bot collaboration](bot-collaboration.md)).
- A worktree is a new checkout: what git ignores in the bot's folder (installed packages, build output, local env
  files) isn't in it, and removing an untouched one deletes what its thread left there ignored.
- On Windows a worktree whose agent process is still in it can't be removed and stays (kept). A host that stops
  while it looks a worktree over looks it over again at its next start (`worktree::recheck`).
- A turn of the chat that ends while tasks still work alerts as done with the bot's words; the Live Activity goes
  on.
- A Live Activity or ongoing notification updated by a push shows the status only; the counts line needs the app
  (the relay passes no more than the status and a date).
- What a thread's agent runs inside its own process (a harness's background agents and shells in the agent's session)
  ends when the thread does: its process and that session's processes are stopped (`Acp::kill`). A program it
  detached into a session of its own (a server from its shell) isn't reached and keeps running; one left listening
  shows among the bot's [dev servers](dev-servers.md). Only some of that holds its task when the turn ends
  ([background work left running](#background-work-left-running)): a background shell a harness keeps in its own
  session, another adapter's in-process background work, and on Windows any other process aren't seen, so a held turn,
  or one a waiting message took first, that ends again while it runs is done, not failed. A detached
  process meant to stay that doesn't listen (a watcher, a daemon) holds its task once, then fails it.
- A thread ends as soon as its task does when nothing waits to follow it, so `after` is for work that is still
  working or waiting.
- The answer to a thread's `send_message` (to a bot or another thread) that comes while the thread's turn still runs
  joins that turn only where the agent takes messages mid-turn (`_session/steering`). Elsewhere it stops the turn
  (`Actor::steer`), and the task ends **Stopped** with no report: `Store::queued_messages`, which keeps a task open for
  a message that waits, doesn't count an answer (`botReply`). Not in a routine's run, whose turn it never stops.
- A routine's run in a thread has its `send_message` to `user` refused as before, and what it wrote reaches the chat when it
  ends.
- A thread on a routine's run or a request can't change the bot's profile or fallbacks, which that turn could in the chat.
- A message in the chat never answers a thread's choice card; one in the thread does, so a client without buttons answers it there.
- A thread's line for what it shared finds that entry only among the chat's messages the client has loaded,
  as a needs-you row does; an older one shows no line, and the line's tap leaves the chat where it was.

Tests: `host/tests/work_e2e.rs` with `tests/fixtures/work_agent.py` (a task's session forked from the chat's and told its brief, a card with `data.task` answered
from the chat, refusals in a thread from each server, the ceiling and the order, first, drop, cut in from the user and
from the bot, replace on a waiting and on a working task, `after` in the same session, stop one and all, retry, an
agent that can't start, a stopped turn dropping the task it added, a deleted bot taking its box and threads, a host
restart mid-task, one its agent keeps working on through the restart reporting once, cut in on a task that follows working one closing nothing, no `bot` or `entry` event for a thread
bot; a routine's run as a task: its source on the wire, waiting for a free thread, its message posted once in its line's
turn with no turn of the bot's, `(pass)`, its progress note, the refusals of a run, stop, a deleted routine's waiting
run, try again, never giving way, an agent that can't start, a host restart mid-run; a task added while answering
another bot reporting to their conversation and answering the request; a
thread's choice card answered by a press, and by the user's message in its thread but not in the chat, a press while the thread works joining its turn or
waiting behind it, taken back and handed over with Send now, ended by stopping its task and not by the chat's
Stop, its file and artifact in the chat and kept with the bot; a run that never sees the chat; a thread's `edit_memory` adding and refused a removal while the user's own turn runs in the chat; a thread
beside another in a repository working in its worktree, an untouched one removed with its branch, a touched one
kept and named in the report, the switch off, a project folder that is no repository and a bot's own folder (a
repository, never a worktree); a message to a working thread
queued, sent twice as one, removed, delivered in the thread's session and in the task's one report, the refusals of a
thread's own id, another bot's task, a waiting task and a routine's run; Send now stopping the turn for the message
and joining it where the agent steers; a message to an ended task reopening it past the ceiling, `add_task` still
refused there, its second report, and a new session told the work where the agent can't load one; a message
waiting behind a thread's card without answering it; Stop dropping what waited; a host restart failing it and the
thread taking a message afterwards; what waited going with a task that gives way; a thread's sign-in asked in the
chat and its task going on in the same thread once signed in, a thread's offer to add a fallback in the chat and new fallbacks reaching a running thread, a thread
that starts on a fallback never forking the chat's session, a thread moving past a signed-out agent told its own work and not the chat; the watchdog's turn in the chat for a thread that makes one
call again and again, and its `(pass)` leaving nothing; `recall_task` and `send_message` to `thread:<taskId>` refused in a
thread); `watchdog_e2e` (a hung host aborted with its mark, the next start reporting it, a second stall within 30
minutes only logged); `memory_files_e2e` (a line a
routine's run in a thread takes out with a shell command is put back); unit tests of a worktree made, removed, kept,
removed once merged and never touched when it isn't Codync's, the kept ones looked over again at a restart
(`recheck`), the walk that removes only merged worktrees no task knows (`tidy_orphans`), and an inherited worktree
known after its earlier task is gone (`known`) (`worktree.rs`), how a bot stands outside its chat (`tasks.rs`), a box stored before the rename read and saved under the new names (`tasks.rs`, `store/model.rs`) and schema 9's rewrite of stored entries (`store/schema.rs`), unit tests of the dispatch order and the `wait` reasons
(`dispatch.rs`), the watchdog's signals (looping, failing, quiet, a card overdue), its hourly hold and its reasons,
only the bot's own tasks watched, a wake-up dropped once its task moved on and its analytics (`watch.rs`), the host
watchdog's verdict, a computer that slept and the mark reported once (`watchdog.rs`), `recall_task` by id, query and
latest, its pages of steps and 30 days (`recall.rs`), `send_message` to `coordinator` refused in a routine's run and a plan thread and while a question waits, its answer passed on as words and closing it, and its end with its task (`ask_chat.rs`), a task ended over a week ago leaving the box for the archive
at host start (`mod.rs`), the archive, parked threads coming back in their session, `threadKeepDays`, paging and an
older host's past tasks (`archive.rs`, `store/archive.rs`), the terminal's Delete old threads choices and older pages
(`tui/app/thread_keep.rs`, `tui/manage/older.rs`), the user's words a dropped turn gave back heard once (`thread.rs`), the agent a new thread starts on (`agent/fallback/mod.rs`), a thread's held message sent again however
old and not once its task ended (`market/agent_sign_in.rs`), a task's end and the restart rule, also for a run (`mod.rs`), a source on the wire (`tasks.rs`), a bot's own work's source (`sources.rs`), the waiting-tasks limit and the title and brief lengths (`tools.rs`), the prompts and the box's lines. Not
covered by a test: a reopened task's kept worktree becoming its folder again and a removed one's thread moving to the bot's folder end to end (the unit test covers the folder), a message to a task whose thread is on a task that followed it, a message that arrives as the task's turn ends (the lock that orders them), a real agent resuming a reopened session, a replaced brief carrying what waited, a worktree reused by a task that starts again, one inherited by a task that follows, a
stopped task's worktree looked over, a task stopped while it waits for a sign-in ending its thread, a worktree's dev server and artifact, git failing, a real agent in a worktree, the host-start reclaim end to end (`tidy` spawning
`tidy_orphans`, `pick_up` settling what `recheck` took),
the Live Activity push itself (the relay isn't in the tests), a routine's time limit in a thread, a lost run at the hourly look, a run the box lost at host start, `send_message` to `bot:<id>` from a run's thread, a thread's voice note, a choice card's timeout and its end at a host restart, the usage and in-a-row limits, the desktop's Add a fallback opening Settings, a report turn that fails, a
thread's dev server, a task sent back to waiting by a restart end to end, a task moving to the past ones end to end,
`recall_task` end to end, a Stop dropping a waiting watchdog wake-up, one dropped because its task ended before its
turn end to end, a newer wake-up taking a waiting one's place, the card reminder's push, a thread's message given back to its task
by a dropped turn end to end (`requeue_unheard` in a thread), and the box's lines in a
known harness's prompt.

## Original messages in conversations

For delegated work, the [conversation](conversations.md#capsule) shows the actual instructions, follow-ups,
reports and replies. The thread links consecutive relays from its coordinator, and the answers to what it asked,
through one capsule. Its own user input stays inline. On a completed-task query the answering fork can submit a history-only result.
The original thread never receives that submission, even after an explicit resume.
