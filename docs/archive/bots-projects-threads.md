---
description: Read when you ask why a bot lives in its own folder and sends work to projects, why worktrees have a mode, or what a thread is told and why that changed.
status: built
updated: 2026-12-28
---

# Bots, projects and threads

**Now:** [work](../features/work.md) ([where a thread works](../features/work.md#where-a-thread-works),
[how its session begins](../features/work.md#how-a-threads-session-begins)) and
[bot workspaces](../features/bot-workspaces.md); how it all fits:
[bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [1. The model](#1-the-model)
- [Rollout](#rollout)

## Goal

One answer to where a bot lives, where its work happens and what a thread is given, in place of the separate plans for a
bot's home and for a thread's profile. A bot can send work to several projects while its own files stay out of them, two
threads and the user never write over each other's files, and a thread knows what its task needs. It answers part of
stage A in [personal agent: daily and project work](../plans/personal-agent-experience.md).

## Decided

Where a bot lives and works ([the design](bots-projects-threads/home-and-worktrees.md)):

- 2026-11-24: A bot always lives in its own folder, and the user's folders are a list of projects on it, the first its default. Why: with a project as its one folder, daily work and every routine's run landed in the user's checkout, and the bot could send work nowhere else.
- 2026-11-24: The project list is each bot's; one for the computer is a later step of the personal agent plan. Why: not recorded.
- 2026-11-24: `add_task` takes any absolute path, and the bot's projects are what it proposes. Why: not recorded.
- 2026-11-24: No `minApp` raise. Why: an older app can still add a project through its old folder picker; it only can't see the list.
- 2026-11-24: Readable names for the bots' own folders are a separate change. Why: not recorded.
- 2026-11-24: The chat no longer loads a project's instructions, MCP servers and skills; threads there do. Why: the daily context stays clean. Changed on 2026-12-02 (#740): the default project's agent settings can reach the chat as live links ([project agent settings](../features/project-agent-settings.md)).
- 2026-11-25: The move home stamps each routine with its old folder. Why: it keeps running where it did.
- 2026-12-03: Every bot uses the shared memory unless the user turned it off, and the `false` the move home had written is taken back once. Why: the default went by whether a bot worked in a project, and all now live in their own folder.

Worktrees:

- 2026-11-24: A worktree mode a bot: Off, Side by side (the default), Always. Why: the first thread worked in the user's checkout and could collide with the user, which Always rules out.
- 2026-11-24: Side by side counts threads in the same repository only. Why: a thread in one repository got a worktree because another worked in a second one.
- 2026-11-24: A task may name its place, over the mode. Why: the bot knows whether a task edits code the user may be touching or builds on the thread before it.
- 2026-11-24: A new worktree is filled from `.worktreeinclude` (copied) and the project's shared folders (linked), before the agent starts. Why: a clean checkout has no installed packages or local config, so a thread reinstalled them or failed. Shared folders are set in Codync, so nothing of Codync's has to be committed.
- 2026-11-24: The user's uncommitted changes are never carried into a worktree. Why: not recorded.

Threads the user starts:

- 2026-11-24: Such a thread leaves the bot's queue and the bot's view, and starts at once with no ceiling. Why: it is the user's, not the bot's dispatch, and the user started each by hand.
- 2026-11-24: It is the bot, in a new conversation: told its name, description, skills and memory. Why: the bot wrote no brief, so it can't be told only its task.
- 2026-11-24: A thread without a bot gets a folder of its own, with versions, which goes with its task. Why: up to six at once shared the user's home folder, with no separation and no versions.

What a thread is told ([the design](bots-projects-threads/threads.md#7-thread-profile-no-fork)):

- 2026-11-24: A thread is told only what its task needs, and none forks the chat's session. Why: the chat talks about many things that have nothing to do with the task, and the brief is the one place what it needs is written. Replaced on 2026-12-19 (#1349): a thread forks the chat again, since one without the chat's context spends more tokens finding out what the chat already knew.
- 2026-11-24: A thread lists only the servers of its source. Why: it read tool descriptions for nothing, and calls were refused one by one. Replaced on 2026-12-19 (#1349): it lists the chat's tools and the host refuses at the call, so a fork reads the chat's history from the prompt cache.
- 2026-11-25: A routine's run and another bot's request are told who the bot is. Why: they act as the bot, not on a brief it wrote.
- 2026-11-29: Threads get computer use and Manage the team when their bot has them, under a lock each (#678). Why: not recorded.
- 2026-11-24: The words are bot, chat, coordinator, task, brief, thread, worker, report and event box ([names](../architecture/file-structure.md#names)). Why: not recorded.

The bot watching its threads:

- 2026-11-25: The bot can ask a thread a question and get its answer (`ask_thread`). Why: a thread read what it was told, but answered only in its report.
- 2026-12-05: The question becomes `tell_thread` with `reply`, whose answer comes as a turn of its own. Why: the call waited up to 60 seconds and held the bot's chat.
- 2026-12-18: `reply` goes too (#1326). Why: the bot never waits on a thread; a thread that needs something asks the bot in their conversation.
- 2026-12-25: `update_task` changes a thread's work, and a message to it is read by its fork (#1638); `tell_thread` and `steer_task`'s `replace` are gone. Why: a thread's own session then holds only what the user typed there, its work and what its forks brought home ([why](../features/work/why-updates.md)).

## Parts

Built before changes went through pull requests, so they name their commit.

| Part | State | Pull request |
|---|---|---|
| 1. A recap when a bot's folder changes | built | `a5fccdbf75` |
| 2. Thread profile, no fork | built | `fb9b7893d3`; replaced in #1349 |
| 3. A user's thread leaves the bot's queue | built | `01f7273f66` |
| 4. A routine names its folder | built | `59e47b5082` |
| 5. Projects, worktree mode, side by side per repository, cleanup every hour | built | `0645b6e70c` |
| 6. Moving bots home, once | built | `0645b6e70c` |
| 7. A task's place, filling a new worktree, threads without a bot in a folder of their own, asking a thread | built | `d9de5d9e1d`; asking a thread replaced in #1326 and #1638 |

## Open decisions

None.

## Not doing

- A button that hands a user's thread's result to the bot: an open question of the plan, with no work on it recorded.
- Readable folder names (`bots/<name>`) and a project list for the whole computer.
- Carrying a project's agent memory into the chat: the chat reads its own folder's.

## 1. The model

```
bot ─▶ project ─▶ thread ─▶ sessions
```

- **Bot**: hands work out and keeps its chat free. It lives in its own folder; it can send work to several projects,
  one of them its default.
- **Project**: where code work lives. A thread's work is always in a project (or the thread's own folder); a git
  worktree of a project is Codync's to manage, kept in Codync's data folder (`~/.codync/worktrees/<bot>/<task>`,
  `~/.codync-dev/…` for Codync Dev; `chat/work/worktree.rs` `root()`), never inside the project.
- **Thread**: does one task at a time, may go on to the next (`after`), and is told only what its task needs.
- **Sessions**: a fallback or a restart gives a thread a new session; the thread goes on.

Three ways work starts:

| | The bot hands it out (`add_task`) | The user starts a thread with a bot | The user starts a thread without a bot |
| --- | --- | --- | --- |
| Where it waits | The bot's event box, under `maxThreads` | No wait: starts at once ([§6](bots-projects-threads/threads.md#6-a-users-thread-leaves-the-bots-queue)) | No wait: starts at once, no ceiling on the computer |
| What the thread is told | The bot's brief ([§7](bots-projects-threads/threads.md#7-thread-profile-no-fork)) | The bot's profile and memory, then the user's own words ([§7](bots-projects-threads/threads.md#a-users-thread-is-the-bot)) | The user's own words, as written, nothing of Codync's |
| What it has of the bot | Skills, memory (to look up), tools for its source | Name, description, skills, memory opening, the same tools | Nothing: the agent's own tools |
| Its result | A report the bot turns into a message in the chat | Read in the thread | Read in the thread |
| The bot sees and steers it | Yes | No | There is no bot |

What was wrong before, from the code of 2026-11-24: [before the plan](bots-projects-threads/before.md). The design of each
part: [home, projects and worktrees](bots-projects-threads/home-and-worktrees.md), [what a thread is](bots-projects-threads/threads.md).
Below, §3 and §4 are the first of these pages, §5 to §8 the second.

## Rollout

Each stage ships on its own, in this order; host-only stages need no client release beyond the version bump.

1. **Recap on a folder change.** Built (`a5fccdbf7`).
2. **Thread profile and no fork** ([§7](bots-projects-threads/threads.md#7-thread-profile-no-fork)). Host only. Built: a routine's run and another bot's request are told who the
   bot is, as a user's thread is (they act as the bot, not on a brief the bot wrote), with only their own paragraph.
3. **A user's thread leaves the queue** ([§6](bots-projects-threads/threads.md#6-a-users-thread-leaves-the-bots-queue)). Host only. Built; `waitedMs` went on `work_finished` (there is no start
   event).
4. **Routine `folder`.** Host + clients (the routine editor). Built: any existing folder for now (projects come in 5);
   a run with one always works in a thread, and a folder that went fails the run.
5. **Projects**: `projects`, `add_task` `folder`, `worktreeMode`, side by side per repository, the Workspace line,
   the clients' Projects section, cleanup in the hourly look (§3, §4). Minor version, every client. Host built: as
   [work: where a thread works](../features/work.md#where-a-thread-works) says. Beyond the plan: the box of threads
   without a bot keeps the home folder as its `cwd` (it gets no projects; stage 7 then gave each of its threads a folder of its own, §5); a thread in a worktree
   doesn't count toward side by side (its checkout is its own); the bot hears a change to its projects as a profile
   update; `projectGitRepos` (bools in `projects`' order) tells the clients which projects are repositories, and
   `gitRepo` means the default project for older apps; schema 14 stores `worktreeMode` in place of the bool.
   `market/verify.rs` keeps checking a connector in the bot's own folder, where the chat's agent starts it now.
   Clients built in the same change (the Projects section and Worktree mode on all four).
6. **Migration** (§3). Needs 4 and 5. Built with 5 (`hub/projects/migrate.rs`). A routine stamped with the old folder
   runs in a thread, as every run now does (threads get computer use and Manage the team from their bot).
7. **A task's place, filling a new worktree, threads without a bot's own folder, asking a thread** (§4, §5, §8). Host
   and clients built, as [work](../features/work.md) says: the desktop's new-thread place menu (Here / New worktree)
   and Own folder, and the Shared folders editor under each git project on the desktop, iPhone, Android and TUI. Beyond the plan: the place is kept in the task's `setup`, so a task
   tried again or replaced keeps it, and `add_task` answers `placeNote` when the place can't apply; the folder of a
   thread without a bot is made as its task is added and goes when the task is deleted (dropped, or by Delete old threads:
   [older threads](../features/work.md#older-threads)), which is when its thread bot and transcript go; a shared folder is linked only into worktrees of its
   project's repository, at the project's place inside it, and the links Codync made don't keep an untouched
   worktree (each link is listed in the repository's `info/exclude`, so a thread can't commit it); a question to a thread (`tell_thread`'s `reply`, `ask_thread`
   before 2.58) is one at a time a thread, and its answer is its own host turn (`Cmd::TaskAnswer`). `hello.threadPlace`, `hello.worktreeFill`,
   `hello.threadFolders` tell the clients.

Docs in the same stages: `docs/features/work.md`, `docs/architecture/conversation-runtime.md` (Work), the user
manual's bots and conversations pages, the site's mockups of bot settings.
