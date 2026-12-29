---
description: Read when you ask why a user's thread is outside the bot's queue, what a thread is told and lists, why threads once didn't fork the chat, or how the bot watched them.
---
# Bots, projects and threads: what a thread is

Part of [bots, projects and threads](../bots-projects-threads.md). As planned in November 2026; what runs now is in [work](../../features/work.md): threads fork the chat again, and the bot's tools for them have other names.

## Contents

- [5. Threads without a bot get a folder of their own](#5-threads-without-a-bot-get-a-folder-of-their-own)
- [6. A user's thread leaves the bot's queue](#6-a-users-thread-leaves-the-bots-queue)
- [7. Thread profile, no fork](#7-thread-profile-no-fork)
- [8. The bot watching its threads](#8-the-bot-watching-its-threads)

## 5. Threads without a bot get a folder of their own

Built (stage 7). Before, such a thread worked in the user's home folder unless one was picked (§2): no separation
between up to 6 at once, no versions, and a home folder kept in git (dotfiles) can be given a worktree of itself.

Each thread without a bot gets `<data dir>/threads/<task id>/`, made when its thread starts and versioned like a bot's
own folder (`agent::versions`: `git init`, the default `.gitignore`, a save before and after each turn). It is the
default choice; **Browse other folders** still picks a project.

- Host: `sources::add_thread` fills `setup.cwd` with it when a thread without a bot has none;
  `workspace::own_folder` counts it as the thread's own, so it never gets a worktree. It goes with the thread bot
  (when the task is deleted with its transcript: [older threads](../../features/work.md#older-threads)).
- Desktop: the folder choice's first item reads **Own folder** instead of the home folder's name; the app stops
  sending `cwd: home` only when `hello` says the host makes the folder (a new flag), so an older host keeps today's.
- Phones and TUI don't start threads today: nothing to change.
- Analytics: `work_added`'s `folder` is `own | other` for threads without a bot.
- Its files don't outlive the thread: they go when its task is deleted.

## 6. A user's thread leaves the bot's queue

Decided (2026-11-24; supersedes shared scheduling). A thread the user starts is the
user's, not the bot's dispatch. It keeps its **task record** (stop, steer, try again, `send` to a thread,
`recall_task` for the user's apps, the watchdog, the hourly look and the worktree rules are built on it) and leaves
the **queue** and the bot's **view**.

| | Before | Built |
| --- | --- | --- |
| Where the task lives | The bot's box | Same box, same `Task`, `source: user` |
| Counts toward `maxThreads` | Yes | **No** |
| Waits for the bot's own turn | Yes (`chat_free`) | **No**: nothing of that turn is in it, and stopping that turn can't drop it |
| Near the usage limit | One thread at a time, on a bot with Slow down near usage limit on (off unless turned on) | Unchanged |
| Counts for side by side (worktrees) | Yes | Yes: two threads in one repository still need two folders |
| In the bot's box summary, `work_status`, `recall_task` | Yes | **No** |
| `steer_task` / `tell_thread` from the bot | Allowed | Refused: not the bot's |
| On the Threads page, steering, messages | As a thread | Unchanged |

- `dispatch::standings`: a waiting `Source::User` task starts whenever it isn't `held` and the usage guard allows,
  without taking from `free`. Tests: `a_users_thread_starts_past_the_ceiling`.
- `tasks::shown` gets a view for the bot that leaves `Source::User` out (`lines`, `work_status`, `recall`); the
  clients' wire keeps every task.
- `steer.rs` / `tell.rs` `tell`: refuse `Source::User` when the bot's agent calls; the user's own `workFirst`,
  `stopWork`, `retryWork`, `send` stay.
- No ceiling is a choice: the user started each by hand. If it ever floods a computer, add a per-computer ceiling for
  user threads, not a share of the bot's.
- Analytics: `waited_ms` on a thread's start.

## 7. Thread profile, no fork

Reversed (2026-12-19: a thread begins as a fork of the chat's session, [work](../../features/work.md#how-a-threads-session-begins)). Decided (2026-11-24): a thread is told only what its task needs, and **no thread forks the chat's session**:
the chat talks about many things that have nothing to do with the task, and the brief is the one place what the task
needs is written.

### What every thread gets

`chat/context.rs` `render_thread(store, cfg, task)` beside `render` (which stays the chat's):

| Part | What it says |
| --- | --- |
| The task | The brief (the bot's, a routine's prompt, another bot's request) or the user's own words |
| Where | Its folder or worktree and branch; not to change the bot's settings to work elsewhere |
| How it ends | Its last message is its report (to the bot's chat, or kept in the thread); `request_decision` when it needs the user; `send_file` and artifacts to share |
| Skills | The bot's skills brief (`market::skills_brief`): how the work gets done |
| Memory | Not in the prompt: the `memory` server to look things up, and the brief carries what the bot knows matters. A user's thread is the exception ([below](#a-users-thread-is-the-bot)) |
| Environment | One line: it runs inside Codync, so it doesn't point the user at the agent's own CLI |
| Dev servers | `dev_servers::BRIEF`: a server it starts is the bot's, listed and stopped there |

No thread gets: Messages, Other conversations, Other computers, `routines::BRIEF`, `work::BRIEF`, the chat so far.
The bot's name, description and memory opening go only to a user's thread ([below](#a-users-thread-is-the-bot)).

### A user's thread is the bot

Decided (2026-11-24): a thread the user starts with a bot is the user talking to **that bot**, in a new
conversation in the thread's folder. The bot handed nothing out and wrote no brief, so the thread can't be told
"only the task": it is told who it is, as the bot is.

| | Bot's task (brief) | User's thread |
| --- | --- | --- |
| Who it is | A thread doing one task; no name | **The bot**: its name and description (the bot's own instructions) |
| Memory | Looked up with the `memory` server | **The bot's memory opening** (its own layer and "yours", as the chat gets it), and the `memory` server |
| Skills, Environment, Workspace, dev servers | ✔ | ✔ |
| The project's `CLAUDE.md` / `AGENTS.md`, `.mcp.json`, project skills | Loaded by the agent from its folder | Same |
| The chat so far | ✗ | ✗: a new conversation |
| Messages, Other conversations, Other computers, `routines::BRIEF` | ✗ | ✗: it has no chat, room or request to answer |
| `work::BRIEF`, box tools (`add_task`, …) | ✗ | ✗: a thread runs no threads |
| How it ends | Report to the bot's chat | The user reads its answers here and may write to it |

So `render_thread` for `Source::User` is the chat's profile part (`render`'s name, description, Environment,
Workspace, dev servers, skills, `KEEP`, memory opening) without its chat-only paragraphs, plus the "How it ends" line
for a thread the user talks to. The setup the user picked for it (model, approvals, login, agent) applies to this
thread only; the bot's own settings don't change. The bot itself still doesn't see the thread (§6).

### By source

| | Bot's task | User's thread | Routine run | Bot request |
| --- | --- | --- | --- | --- |
| `chat`: `request_decision`, `send_file`, artifacts | ✔ | ✔ | as today | as today |
| `chat`: box, profile, fallback tools | ✗ | ✗ | ✗ | ✗ |
| `memory`, connectors, Composio, `workflows` | ✔ | ✔ | ✔ | ✔ |
| `routines` + its paragraph | ✗ | ✗ | ✔ (progress note, follow-ups) | ✔ (an asked bot runs its own routine) |
| `team` (`list_bots`, `message_bot`) | ✗ | ✗ | ✔ | ✔ (`message_bot` refused with why, as in the chat) |
| `computer`, `manage` | when the bot has them | when the bot has them | when the bot has them | when the bot has them |

The routine and request columns are the rules of `work.md`, "Other sources", written as a profile. The `computer` and `manage` row was ✗ for every source until threads got both, under the computer lock and the team lock ([how a thread's session begins](../../features/work.md#how-a-threads-session-begins)); since then a bot with either takes its routine runs and requests in its box too, like every bot.

### The tools, by name

Besides the agent's own tools (files, shell, web) and what the agent loads from its folder itself (the project's
`CLAUDE.md` / `AGENTS.md`, `.mcp.json`, project skills):

| Server | A thread lists | A thread doesn't list |
| --- | --- | --- |
| `chat` | `send_message` to its own bot and its siblings, `work_status` ([to its siblings](../../features/work.md#threads-talking-to-each-other)), `request_decision`, `send_file`, `publish_artifact`, `list_artifacts`, `start_dev_server`, `list_dev_servers`, `dev_server_logs`, `stop_dev_server` | the reaction tool (no chat message to react to), the save-a-skill tool (open: a thread that worked out a way of working says so in its report), `add_task`, `steer_task`, `recall_task`, the profile and fallback tools |
| `memory` | `search_memory`, `read_memory`, `search_history`, `edit_memory` (writes the bot's memory as the thread's own turn, as today) | |
| connectors, Composio, `workflows` | as the bot has them | |
| `routines`, `team` | only on a routine's run or a request (table above) | otherwise |
| `computer`, `manage` | when the bot has computer use / Manage the team | otherwise |

### The prompt, a draft

The system prompt of a thread on the bot's own task (`render_thread`); the other sources change the "How it ends"
paragraph and add their own (routine, request):

```text
You are doing one task for the user, through Codync. The user talks to Codync from its phone, desktop or terminal
app, not in <agent>'s own CLI, so don't point them at its commands or shortcuts.

Task: everything you know about it is in the message below. You don't see the conversation it came from; if
something you need isn't there, look it up (memory, the files) before you ask.

Where: you work in <folder> [a git worktree of <project> on branch codync/<slug>, from its last commit: the user's
uncommitted changes are not in it]. Keep to it; don't change Codync settings to work elsewhere.

How it ends: your last message is your report. It goes to the bot that gave you this task, which tells the user, so
say what you did, what you found, what is left, and where (files, branch). When you need the user to choose, call
request_decision; to hand over a file or a page, send_file or publish_artifact.

Memory: what the user and the bot have kept is searchable with search_memory and read_memory; save what you learn
that should outlast this task with edit_memory.

Dev servers: <dev_servers::BRIEF>

Skills you can use when they fit the request:
- <name>: <description> (read <path>/SKILL.md before using it)

<KEEP>
```

The first message is the brief as today (`work::prompts::task_prompt`, without what it says now to override the
chat's prompt). A user's thread gets the bot's profile instead ([above](#a-users-thread-is-the-bot)).

### How a thread is used

1. **Handed out.** In its chat the bot calls `add_task {title, brief, folder?, place?, after?}`; the task waits in
   the event box. (A user's thread: `startThread`, no wait, §6.)
2. **Started.** The dispatcher has a seat: it makes the thread bot (the bot's config with the task's setup), picks its
   folder or worktree (§4) and fills a new worktree, then opens a new session with `render_thread` and the brief as
   the first message.
3. **Working.** The thread uses the agent's tools in its folder. A choice or approval shows as a card in the bot's
   chat (a user's thread: in the thread), and the thread waits on it, keeping its seat (until 2.55.0 it lent it to the next task).
4. **Watched.** The bot reads it with `work_status` and `recall_task`, corrects it with `tell_thread`, asks with
   `tell_thread`'s `reply`, restarts it with `steer_task replace` or ends it with `steer_task stop`. The user can
   open the thread and write to it.
5. **Reported.** Its turn ends: the last message is the report; the bot gets a turn with it and tells the user (a
   user's thread: it stays in the thread). Its worktree is removed or kept (§4).
6. **Next or gone.** A task that follows it (`after`) goes on in the same thread and session; otherwise the thread
   ends (its agent stops, its transcript stays), and it is deleted only as the user's Delete old threads says ([older threads](../../features/work.md#older-threads)).

### No fork

- `sources::from_chat` goes; `dispatch::fork_source`, `threads_fork`, `task.fork_from`, `task.fork_failed` and
  the actor's fork path in `agent/bot/session.rs` go with their tests and the `work.md` text about forks. A task
  that follows another (`after`) still goes on in that thread's session.
- `capacity.chat_free` stays for the bot's own tasks: stopping the turn that added a task drops the task, so a
  task still starts once that turn ends (a room's turn no longer does: it runs in the member's chat in the group). A user's thread
  doesn't wait for it ([§6](#6-a-users-thread-leaves-the-bots-queue)).
- The brief carries the weight: `add_task`'s `brief` description and `work::BRIEF` say the thread knows nothing of
  the chat, so the brief has the goal, what is known, the user's words that matter and what done looks like. The
  user's words of the turn are already kept with the task (`words`, `notes`) and still go to the thread.

### Host

- `render_thread`, with a test per source for what is in and out (never `work::BRIEF`, the bot's name or its memory
  opening).
- `agent/bot/session.rs`: a thread's new session renders `render_thread` from its task; `context::adopt` and the
  snapshot bookkeeping take that text as they take the chat's.
- `Session::mcp_servers`: a thread lists only its source's servers; the `chat` server started with `--thread`
  lists only what a thread may call, `refuse_chat_only` stays as the guard behind it.

### How to check

- Tokens: a new thread's first-turn input tokens before and after, one Claude and one Codex thread.
- Behavior: `thread_tool_refused` (new event, by tool) falls to near zero; measured before the change.
- Quality: the same five briefs before and after; a thread that asks for chat context it no longer has means
  `work::BRIEF` must ask for fuller briefs.

## 8. The bot watching its threads

What the bot has today (`chat` server; for its own tasks, routine runs and requests, not a user's threads after §6):

| To | Tool |
| --- | --- |
| See what each thread does now | `work_status` (status, the thread's activity line, why a task waits) |
| Read a thread's steps | `recall_task {task}` (30 steps a page, `before` for the page before) |
| Correct its direction | `tell_thread {thread, text}` (after its running turn; `now` into it) |
| Start it again from a new brief | `steer_task replace` |
| End it | `steer_task stop` |
| Reorder | `steer_task first` / `now` |

Missing: a question with an answer. `tell_thread`'s words are read, but the thread's answer comes only in its report.

Built (stage 7): `tell_thread {thread, text, reply: true}`. The question goes into the thread's running turn as
`tell_thread`'s words do, marked as the bot asking; the thread answers with one short message (not its report) and
goes on with its task. The bot's call returns at once and the answer arrives later as a turn of its own in its chat, as
a `message_bot` reply does: nothing waits ([asynchronous by default](../../architecture/conversation-runtime.md)). Before
2.58 this was `ask_thread`, whose call waited up to 60 s for the answer and so held the bot's chat; that was the
reason to fold it into `tell_thread`. Analytics: `work_told` with `reply`, `thread_replied` with
`outcome: answered | undelivered | unanswered`.
