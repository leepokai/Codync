---
description: Read when you ask what went wrong before bots had projects, as to where a thread worked, what it was given and how it was scheduled.
---
# Bots, projects and threads: before the plan

Part of [bots, projects and threads](../bots-projects-threads.md). As planned in November 2026; what runs now is in [work](../../features/work.md).

## Contents

- [2. Before this plan (dev, 2026-11-24)](#2-before-this-plan-dev-2026-11-24)

## 2. Before this plan (dev, 2026-11-24)

What the code did, read from it, before any change here. Kept as the reason for each part; what was planned instead is
[the model](../bots-projects-threads.md#1-the-model), and what runs now
[work](../../features/work.md).

### Where a thread works

| Who started it | Its folder |
| --- | --- |
| The bot (`add_task`) | The bot's `cwd`: its own folder (`~/.codync/bots/<id>/workspace`) or its project. `add_task` takes no folder |
| The user, with a bot | `setup.cwd` if picked, else the bot's `cwd` |
| The user, without a bot | The folder picked, else the user's **home folder** (`ThreadStart.tsx` sends `cwd: home`; the box `work::plain` has `cwd` = home) |
| A task that follows another (`after`) | That thread's folder or worktree |
| A routine's run, another bot's request | The bot's `cwd`, never a worktree |

It gets a worktree only when all hold (`dispatch::plan`, `beside`): the folder is a git repository, the bot's
`threadWorktrees` is on, the folder isn't the bot's own, and **another thread of the bot is already working**
(`side_by_side` = any working thread of the bot, in any folder). So the first thread works in the user's checkout.

### What a thread is given

- **The bot's whole system prompt** (`agent/bot/session.rs` renders `context::render(&hub.store, &self.cfg.as_owner())`;
  only the Workspace line is the thread's): name and description, the Environment paragraph, Messages, Other
  conversations, Other computers, Workspace, `dev_servers::BRIEF`, `routines::BRIEF`, **`work::BRIEF`** (call
  `add_task`), skills, `KEEP`, the bot's memory opening.
- **A contradiction**: `work::BRIEF` tells it to hand work on with `add_task`, which is refused in a thread; the task
  prompt (`work::prompts::task_prompt`) overrides it each time.
- **The bot's whole tool set**: `connectors`, `chat`, `team`, `memory`, `routines`, `workflows`, Composio
  (`Session::mcp_servers`); only `computer` and `manage` are off (`dispatch::thread_bot`). What a thread may not
  do is refused **when called** (`work::refuse_in_thread`, `refuse_chat_only`, `acting_as`), so it reads the box,
  profile, fallback, `team` and `routines` tool descriptions for nothing.
- **A fork of the chat's session** for the bot's own task in its folder on its own agent and login
  (`task.fork_from`, `dispatch::fork_source`, `sources::from_chat`): the thread carries the whole chat.

### How a user's thread is scheduled

`startThread` with a bot (`sources::add_thread`, `Source::User`) puts a task in the bot's box: it waits for a place
under `maxThreads` beside the bot's own tasks and for the bot's own turn to end (`dispatch::standings`,
`capacity.chat_free`), and the bot reads it in the box summary of every turn (`tasks::lines` → `shown`, no filter
by source) and in `work_status`. Without a bot it goes to the hidden box `Agents` (`BotConfig::plain`), never
waits on a bot, and shares that box's 6 places.

### Where it can go wrong

From the code above, most harm first:

1. **The first thread works in the user's checkout.** No worktree until a second thread runs; the user editing the
   same files at the same time collides with it. ([Worktree mode](home-and-worktrees.md#worktree-mode) **Always** fixes it.)
2. **A new worktree is empty of what isn't committed**: no `node_modules`, no `.env`, none of the user's
   uncommitted changes. A thread reinstalls or fails on missing config. ([Filling a new worktree](home-and-worktrees.md#filling-a-new-worktree).)
3. **Handing work out is a prompt rule only** (`work::BRIEF`, `EACH_TURN`): a bot that does long work in its chat
   leaves the user without it until the turn ends.
4. **A user's thread queues behind the bot's work** and is shown to the bot. ([§6](threads.md#6-a-users-thread-leaves-the-bots-queue).)
5. **A bot reaches one folder**: `add_task` has no folder. ([§3](home-and-worktrees.md#3-bot-home-and-projects).)
6. **A thread carries the chat**: by fork, every word of it; without one, the whole chat prompt and tool list.
   ([§7](threads.md#7-thread-profile-no-fork).)
7. **Kept worktrees pile up**: they stay until merged and are looked at again only at host start.
8. **Side by side is counted across repositories**: a thread in B gets a worktree because one works in A (the
   `ponytail` note in `dispatch.rs`).
9. **Threads without a bot share the home folder**: up to 6 at once in `~`, no versions. ([§5](threads.md#5-threads-without-a-bot-get-a-folder-of-their-own).)
