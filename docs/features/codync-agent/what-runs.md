---
description: Read before you list processes in the host or a crate, or when a bot stands still around a turn (`bot_held_up`, "a bot is held up" in the log).
---

# What runs on the computer

The host asks which processes run as a thread's turn begins, and again before it says that the turn is over: what the
agent left running in the background holds the thread's task
([background work](../work.md#background-work-left-running)). An idle agent stops only when it left nothing running, and
what it left listening shows among the bot's [dev servers](../dev-servers.md). A bot that waits for the answer takes no
message meanwhile, so the answer must come at once.

## Contents

- [How it is read](#how-it-is-read)
- [Never by `ps -A`](#never-by-ps--a)
- [When a bot is held up](#when-a-bot-is-held-up)

## How it is read

- **`process::list_processes`** gives every process with its parent and the kernel's name for it, from the system's own
  table: `libproc` on macOS, `/proc/<pid>/stat` on Linux, a Toolhelp snapshot on Windows. On macOS and Linux that name
  is cut to 15 characters, a process that ended and waits for its parent (a zombie) is left out, and a list without the
  process that asked counts as a failed read, never as a computer where nothing runs.
- **`process::tree`** (Unix) gives one agent with what runs under it, and what each was started with
  (`JobProcess::args`). On macOS a process goes by the first of those, as in `ps`, since the kernel's name is its
  file's: Claude Code's is a version number. Codync's MCP servers are told from a command of its CLI by the second
  (`codync-host mcp`).
- **Arguments are read for an agent's own tree alone.** They are in each program's memory, not in the table: a program
  can hold up whoever reads them, and its variables, keys included, come along on macOS. The read has 2 seconds; after
  that the tree keeps the kernel's names and has no arguments.

## Never by `ps -A`

**Decision (2027-01-01):** the host doesn't run `ps` to find out what an agent runs. On a Mac under load `ps -A` hangs.
It was measured beside a read of the same table, on a Mac at a load of 25 to 140 (2026-12-31 and 2027-01-01):

| | `ps -A -o pid=,ppid=,comm=` | the table itself |
| --- | --- | --- |
| Median | 0.13 to 0.2 s | 0.01 s |
| Slowest | 36 s, 11.7 s, 4 s | 0.12 s |

For those 36 seconds a thread whose agent had just been signed in stood still, with the agent's answer there and nothing
in the log. While one `ps -A` hung for 11.7 s it used 0.09 s of the processor, and `ps` for one process took 3 ms. What
it hangs on isn't known.

What still runs `ps`:

- **The search for programs left in a worktree** (`host/src/chat/work/leftovers.rs`): `ps -U` for the user's own, stopped
  after 20 s, and on macOS `lsof` for the folder each works in, with 20 s of its own. No turn waits for it, but a task's
  report does when the task's [worktree](../work.md#worktrees) goes as it ends. Whether `ps -U` hangs as `ps -A` does
  wasn't measured.
- **A question about one process**: when it started (`host/src/dev_servers/platform.rs`), or whether it still runs
  (`host/crates/network/src/sessions.rs`).

## When a bot is held up

A bot that waits over 5 s for one of these says so in the log while it waits (`a bot is held up`, with `by`), and is
counted once it goes on ([`bot_held_up`](../../reference/analytics-events.md)):

- **`programs`**: the read above, and of what listens on a port. A thread waits for it as its turn begins and ends, and
  every 15 s while its task waits for what the turn left running.
- **`folder_version`**: the bot's own folder saved before a turn, which has [10 seconds](../bot-workspaces.md#versions).

The other looks at what an agent runs (as it sits idle, before a rebase or a restart) are made the same way and aren't
watched.
