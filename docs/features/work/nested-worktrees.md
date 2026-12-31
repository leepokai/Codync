---
description: Read when a thread's worktree stays though its own work is merged, or before you change what removes worktrees.
---
# Worktrees inside a worktree

Projects' own rules, and Claude Code for its sessions and subagents, make worktrees in `.claude/worktrees` of the
checkout they work in. For a thread that is a folder inside its own [worktree](../work.md#worktrees). Projects ignore it, so
`git status` of the outer one says nothing about it, and removing the outer folder deleted what was in there, work
that wasn't committed anywhere included.

## What keeps the folder

Before Codync removes a worktree that is over, it looks at every other worktree inside its folder
(`host/src/chat/work/nested.rs`). The folder stays, with all that is in it, while one of them:

| | `reason` of `worktree_held_by_nested` |
|---|---|
| has changes that aren't committed, new files too (not what git ignores) | `changes` |
| is on no branch, with commits that no branch, remote branch or tag has | `commits` |
| is locked (`git worktree lock`; Claude Code locks those it works in) | `locked` |
| has an agent working in it | `agent` |
| can't be read, or who works there can't be told | `unread` |

- **Commits on a branch don't hold it.** The branch is the repository's and stays: Codync deletes only the branch it
  made for the thread.
- Other programs in one (a dev server, a build) stop when the folder goes, as those in the outer one do. When it stays,
  the task's end still stops what its thread [could have left running there](../work.md#worktrees), and a build another
  agent runs through its shell looks the same: that agent goes on, its build doesn't.
- **On Windows no agent is looked for**: Codync doesn't list what runs there. A folder an agent works in stays all the
  same, since Windows won't move it ([limits](../work.md#limits-of-this-version)), but that counts as
  `worktree_remove_failed` (`move`), and the report doesn't say what holds it.
- The one check covers every way a worktree goes: the end of its task, the hourly look, host start, a thread or a
  bot that was deleted, a workflow's step, a thread from another computer.
- A folder whose own `.git` is gone (what a removal cut short left) is asked the same, with its worktrees looked for
  on disk. No thread starts in such a folder, and one that worked there goes on in its task's folder.

## When it goes after all

A held worktree is a kept one, so it is looked at again: every hour and at each host start while its task is in the
bot's box, only at host start for a deleted bot's, a workflow step's or another computer's. Once everything in it is
committed on a branch, and nothing is locked or at work there, it goes like any other.

The task's report names the worktree that holds the folder and why, so that the bot can tell the user. A thread from
another computer is looked over there once it has reported, so only that computer's `host.log` says it.

## What isn't looked for

A clone, or a worktree of another repository, inside a folder git ignores: ignored files count as nobody's work, as
everywhere in Codync's look at a worktree. One in a folder git doesn't ignore shows as an untracked folder, which keeps
the worktree.

## The maintainer's cleanup script

`tools/cleanup-dev-leftovers.py` is stricter: a worktree stays while one inside it stays by the script's own rules
(commits that aren't in `origin/dev`, for example), and those inside go first, with their branches
([cleaning up leftovers](../../guides/dev-app/cleaning-up.md)).
