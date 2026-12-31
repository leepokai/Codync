---
description: Read when you ask why a bot lives in its own folder and sends work to projects, or why worktrees have a mode, are counted per repository and are filled from two lists.
---
# Bots, projects and threads: home, projects and worktrees

Part of [bots, projects and threads](../bots-projects-threads.md). As planned in November 2026; what runs now is in [where a thread works](../../features/work.md#where-a-thread-works).

## Contents

- [3. Bot home and projects](#3-bot-home-and-projects)
- [4. Worktrees](#4-worktrees)

## 3. Bot home and projects

### Problem

A bot has one folder, `cwd`: its **own folder** (`~/.codync/bots/<id>/workspace`, the default) or a **project** the
user picks in its settings. That one field means where the bot *is* (its chat, routines, calls, group turns) and
where *code work* happens.

- **Moving the desk reset the chat's context.** Any `cwd` change restarts the agent (`agent/bot/queue.rs`, the
  `restart` check) with a fresh session. Fixed: the recap now carries over (`a5fccdbf7`).
- **Daily work lands in the repository.** With a project as `cwd`, the chat, every routine run and every group turn
  start in the user's checkout; files the bot writes for itself go there, with no versions.
- **The bot can't send work elsewhere.** `add_task` has no folder, so a bot that should work on two repositories
  needs two bots.

What a project as `cwd` gives today, and keeps giving to threads after the change: the agent loads the project's
`CLAUDE.md` / `AGENTS.md`, `.mcp.json`, project skills and the agent's own memory for that folder.

### Proposal

| | Before | Built |
| --- | --- | --- |
| Bot's `cwd` | Own folder or a project | **Always its own folder** (its home) |
| Projects | One, as the bot's `cwd` | A list on the bot, `projects` (0..n), the first its default |
| Bot's own threads (`add_task`) | The bot's `cwd` | A folder the bot names (`folder`), else its default project, else its home |
| Threads the user starts with the bot | Bot's `cwd` or a picked folder | The bot's default project, else its home; any folder can still be picked |
| Routine runs, group turns, calls | Bot's `cwd` | Home; a routine may name a folder |

```
~/.codync/
  bots/<bot id>/
    workspace/          the bot's cwd, always (git versions per turn, uploads/ inside)
    bot-memory/         this bot's memory
    artifacts/, files/  what it published / file snapshots
  shared-memory/        "yours", shared by every bot that uses it
  worktrees/<bot id>/<task id>/   worktrees Codync makes in a project
  threads/<task id>/    a thread without a bot (§5)

<a project the user owns>/   never written by Codync itself; threads work here or in a worktree of it
```

Nothing of the bot's (identity, memory, uploads) goes into a project.

### Host

- `BotConfig`: `projects: Vec<String>` (absolute, existing folders, validated like `cwd` in `hub/validate.rs`;
  registry JSON stays untrusted). `cwd` is always `agent::workspace::path(id)`.
- `add_task` gains `folder` (any absolute path: [decided](../bots-projects-threads.md#decided)) and `place` ([below](#a-task-names-its-place)). The bot's
  instructions (`chat/context.rs`, the Workspace line) list its projects and say: code work in a project goes to a
  task with that folder; read a project's files with explicit paths; never change its own folder.
- `startThread` without `setup.cwd` uses the bot's first project, else its home.
- Routines: optional `folder` (a project, or home when absent).
- Everything that creates or edits a bot with a project `cwd` maps it into `projects`: `createBot`/`updateBot`,
  the manage tools (`chat/manage.rs`), import (`import/mod.rs`), templates and the marketplace check
  (`market/verify.rs`).
- What reads `cfg.cwd` and means "the project" moves to the thread's or the default project: the terminal tab
  (`api/bots.rs` `hub.terms.shell`), a call's "Folder" line (`chat/calls/context.rs`), the team directory
  (`chat/team/directory.rs`), `start_dev_server`'s base (`dev_servers/tools.rs`), `gitRepo` on the wire
  (`hub/sync.rs`: per project).
- `session.rs` `avoid_clashes` reads MCP server names from the folder a session starts in: at home it no longer sees
  a project's `.mcp.json`; a thread in the project does.

### Migration

At host start, once: a bot whose `cwd` isn't its own folder gets `projects = [cwd]`, `cwd` = its own folder (made and
versioned as for a new bot), and a "recap owed" mark the actor reads at start (the recap needs a live session, which a
migration before the actor runs doesn't have). Groups and threads are not touched; a working thread keeps its folder
until its task ends. Moving the bot home flips `workspace::is_managed`, so the migration also:

- Leaves `sharedMemory` as it is: every bot uses "yours" unless the user turned it off. (It once stamped `false` where
  unset; `unstamp_shared_memory` takes that back, once.)
- **Moves its uploads**: `bots/<id>/uploads` into `workspace/uploads` (`uploads::root` changes with `is_managed`).
- **Stamps each routine with the old folder**, so it keeps running where it did; not on a bot whose routines run in
  its chat (computer use, Manage the team), whose runs keep those tools and run at home.
- Notes that the harness's own memory changes folder: `own_memory` writes its switch into the home folder, and the
  Memory screen's Claude Code section (`chat/memory/api.rs` `project_memory`, keyed by `cwd`) shows the home's.

### What the chat gives up

At home the chat's agent no longer loads the project's `CLAUDE.md` / `AGENTS.md`, `.mcp.json`, project skills or
the agent's memory for that folder; threads in the project still do. **Built since:** the default project's agent
config comes back to the chat as live links (on by default for bots that had a project, offered to new ones):
[project agent settings](../../features/project-agent-settings.md). The agent's own memory for the project folder
doesn't. Questions about the code are answered by
reading with explicit paths or by a thread. That is the point (daily context stays clean), and a visible change for
users who chat with a "coding bot": the manual says it.

### Wire and compatibility

Additive ([compatibility](../../reference/compatibility.md)): bots gain `projects`; `cwd` stays (always the home). An
older app that sets `cwd` to a project gets it moved into `projects` as the first one, so its "Choose project
folder…" keeps doing what the user meant; it shows **Own folder** afterwards and can't list projects ([decided](../bots-projects-threads.md#decided)).

### Clients (all four, same change)

- Bot settings, **Workspace** → **Projects**: the list (add with the folder picker and its recent workspaces, remove,
  make default) and the [worktree mode](#worktree-mode) under it when a project is a git repository. **Own folder** is
  no longer a choice; the home path shows read-only with a copy action.
- New thread (desktop Threads page, and built on the phones: `NewThreadView`, `NewThread.kt`; the TUI once it starts
  threads): the folder chip lists the bot's projects first, then recent, then browse. The phones list the bot's
  projects and its own folder (without a bot, a folder of its own), then **Browse other folders**, the folder picker
  with the computer's recent folders.
- Desktop, iPhone, Android, terminal UI; user manual (`web/content/docs/bots.mdx` "Workspace", `working-folders`,
  `conversations.mdx`), and the site's mockups of bot settings.

### Analytics

`bot_project_added` / `bot_project_removed` (count only), `work_added` gains `folder: home | project | other`,
`bot_projects_migrated` (count). Never paths.

## 4. Worktrees

### The rules, applied to the thread's folder

- **Where**: `~/.codync/worktrees/<bot id>/<task id>`, branch `codync/<title-in-lowercase-dashes>` (`-2`, `-3` when
  taken), from the commit the project is on. When the thread's folder is a subfolder of the repository, the agent
  starts in the same subfolder of the worktree.
- **When**: by the bot's [worktree mode](#worktree-mode), or the task's own [place](#a-task-names-its-place). Routine
  runs and other bots' requests never get one; a task that follows another stays in that one's folder; the bot's
  home and a thread's own folder never get one.
- **After**: a worktree with nothing uncommitted whose branch is unchanged or merged is removed with its branch;
  anything else is kept and the report names the branch and folder. Orphans go once merged (a week after their last
  task, or when the bot is deleted). Codync never merges, rebases, resets or force-deletes a branch with work on it,
  and never touches a worktree it didn't make.
- **Fails**: no commit yet, git missing, a checkout hook fails: the thread works in the folder itself, logged.

### Worktree mode

`threadWorktrees` (a bool) becomes `worktreeMode`: `off | sideBySide | always`, `sideBySide` unless set.
`beside` in `dispatch.rs` becomes: `always`, or `sideBySide` and another thread works in the same repository.
**Always** gives every thread of the bot's own work or the user's a worktree, the first included, so the user's
checkout is never touched. The wire keeps `threadWorktrees` for older apps (true unless `off`; turning it on from
`off` sets `sideBySide`, off sets `off`, so saving another field never drops `always`). Settings shows the three
choices with one line each. Analytics: `worktree_mode` on `bot_updated`, `place` on `work_added`.

### Count side by side per repository

`side_by_side` is `tasks::working(tasks) > 0` today. With threads in several projects, count only working
threads whose folder is in the same repository (same `git rev-parse --show-toplevel`). Removes the `ponytail` note.

### A task names its place

Built (stage 7). `add_task` gains `place: here | worktree` (absent: the bot's mode decides). The bot knows whether a task
edits code the user may be touching, or should build on the work of the thread before it; the mode is the default,
the task the exception. `startThread`'s setup takes the same choice from the new-thread page.

### Filling a new worktree

Built (stage 7). A new worktree is a clean checkout: no ignored folders (`node_modules`, `target`, `.venv`), no local
config (`.env`), none of the user's uncommitted changes. Two lists the project keeps, read from the project's main
checkout:

- **`.worktreeinclude`** at the repository root: ignored files to **copy** into each new worktree (`.env`,
  `.env.local`, editor settings). Literal paths only; a path that is tracked, missing or not ignored is skipped.
- **Shared folders**: ignored folders to **link** into each new worktree (`node_modules`, `.cache`), set per project
  in Codync (a project row's settings) so nothing Codync-specific has to be committed.

Copied or linked before the agent starts, so the first turn finds them. The user's uncommitted changes are never
carried: the report says the worktree started from the last commit. Each copy or link failure is logged and counted
(`worktree_fill_failed`, `stage`), never fatal.

### Cleanup

Kept worktrees were looked at again only at host start. With threads in several
projects that can pile up, so the hourly look (`sweep.rs`) also checks them. Built with projects (stage 5).

### How another tool does it

Orca (an open-source agent IDE, read from its docs and `worktree-logic.ts`, 2026-11-24): every task gets a worktree,
never the main checkout; the one handing out work names its place each time (`--worktree current | new-child |
new-top-level`, `--repo` for another project, `--on` for another computer); worktrees live outside the
repository under one folder (`<workspaceDir>/<repo>/<name>`, per repository overridable); and `.worktreeinclude`,
shared folders and a setup script fill a new one before the agent starts. [A task names its place](#a-task-names-its-place)
and [filling a new worktree](#filling-a-new-worktree) take the two ideas that fix the first two problems in [§2](before.md#where-it-can-go-wrong).
