---
description: Read when changing how a dispatching bot names a Git branch and its worktree.
---
# Worktree names

A bot can send `worktreeName` with `add_task` before the worker starts. Follow the project's branch conventions.
For example, `fix/login` gives the branch `fix/login` and the folder `fix-login--<task id>` inside the bot's
worktrees. The ID keeps reused names distinct across repositories and restarts. A name never requests a
worktree by itself. Existing checkouts and work inherited from another thread keep their names.

The host that creates the checkout checks the suggestion, including for a remote request. Use two parts separated
by one slash, up to 64 characters total. Use lowercase ASCII letters, digits and interior hyphens. Avoid Windows
device names. Git claims the branch during creation. For collisions the host tries suffixes from `-2` to `-20`.
If the proposal is blocked (for example, an existing `fix` branch prevents `fix/login`) or all variants are taken,
it uses the automatic name. It reserves the directory separately and checks that a named folder matches the branch before cleanup.

An absent or invalid suggestion leaves the title-based branch and task ID folder in place. A thread started
directly in the app uses its initial title without waiting for a model. The host records only the naming category
in `work_added`, never the proposed name.
