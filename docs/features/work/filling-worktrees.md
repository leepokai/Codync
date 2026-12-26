---
description: Read before you change what a new worktree gets from the main checkout (`.worktreeinclude`, shared folders, `work/fill.rs`), how links in it are copied, or what is left out.
---
# Filling a new worktree

A new worktree is a clean checkout: none of the main checkout's ignored files, none of the user's uncommitted
changes. Right after Codync makes one, before the thread's agent starts (`work/fill.rs`, from `worktree::enter`;
not for a worktree a task already had):

- **`.worktreeinclude`** at the top of the main checkout lists ignored files or folders to **copy** in (`.env`,
  `.env.local`, editor settings): one literal path a line, relative to the repository's top, `#` for a comment. A
  path that is absolute, leaves the repository, is missing, tracked or not ignored (`git check-ignore`, which also
  passes over tracked paths) is passed over, logged. In the Codync repository a post-checkout hook reads the same file
  first, as gitignore patterns, to clone build folders ([build cache](../../guides/build-cache.md)); its lines start with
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

## Links, and what is left out

- **A link is copied as a link**, never followed. One inside a listed folder that leads elsewhere in that folder stays
  relative and leads to the copy's own; any other gets its target's full path, so a listed `.env` that is a link keeps
  reading the same file. Like a shared folder, it needs Developer Mode on Windows.
- **No folder on the way to a listed path may be a link**, in either checkout, nor one on the way to a shared folder's
  place in the worktree. Such a path isn't filled: a failure like any other.
- **The user's credentials and shell startup files** (`sandbox::private_paths`) are left out of a repository that holds
  the user's home, also as a failure.
- **A listed folder's copy stops at its first failure**: what was copied until then stays, the rest is missing. A
  home's `.config`, with `.config/gh` in it, can so arrive without its harmless files; list those one by one.
- A socket or a pipe is passed over.

`fill.rs` works through folders held open (`cap-std`), so a path is never checked and then opened again by its name.
Keep that when you change it: on macOS a file is cloned with `fclonefileat` and its `NOFOLLOW` flag.
