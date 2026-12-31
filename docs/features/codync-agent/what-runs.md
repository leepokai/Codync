---
description: Read before you list processes in the host or a crate, or when a bot stands still around a turn (`bot_held_up`, "a bot is held up" in the log).
---

# What runs on the computer

The host asks which processes run before it says that a thread's turn is over: what the agent left at work holds its
task ([background work](../work.md#background-work-left-running)), its [dev servers](../dev-servers.md) show, and an
idle agent stops only when nothing runs under it. The bot takes no message until it has the answer, so the answer must
come at once.

## Contents

- [How it is read](#how-it-is-read)
- [Never by `ps -A`](#never-by-ps--a)
- [When a bot is held up](#when-a-bot-is-held-up)

## How it is read

- **`process::list_processes`** gives every process with its parent and the kernel's name for it, from the system's own
  table: `libproc` on macOS, `/proc/<pid>/stat` on Linux, a Toolhelp snapshot on Windows. A process that ended and
  waits for its parent (a zombie) is left out. A list without the host's own process counts as a failed read, never as
  a computer where nothing runs.
- **`process::tree`** (Unix) gives one agent with what runs under it, and what each was started with
  (`JobProcess::args`). On macOS a process goes by the first of those, as in `ps`, since the kernel's name is its
  file's: Claude Code's is a version number. Codync's MCP servers are told from a command of its CLI by the second
  (`codync-host mcp`).
- **Arguments are read for an agent's own tree alone.** They are in each program's memory, not in the table: a program
  can hold up whoever reads them, and its variables, keys included, come along on macOS. The read has 2 seconds; after
  that the tree keeps the kernel's names and has no arguments.

## Never by `ps -A`

**Decision (2027-01-01):** the host doesn't run `ps` to find out what runs. On a Mac under load `ps -A` hangs. It was
measured beside a read of the same table, on a Mac at a load of 25 to 140 (2026-12-31 and 2027-01-01):

| | `ps -A -o pid=,ppid=,comm=` | the table itself |
| --- | --- | --- |
| Median | 0.13 to 0.2 s | 0.01 s |
| Slowest | 36 s, 11.7 s, 4 s | 0.12 s |

In the 36 seconds a thread that had just been signed in stood still, its answer there and nothing in the log. While one
`ps -A` hung for 11.7 s it used 0.09 s of the processor, and `ps` for one process took 3 ms. What it hangs on isn't
known.

What still runs `ps`: looking for programs left in a worktree once its task ended (`chat/work/leftovers.rs`, stopped
after 20 s; no turn waits for it), and questions about one process.

## When a bot is held up

A step around a turn that takes over 5 s is logged while it lasts (`a bot is held up`, `by`), and counted once it is
over: [`bot_held_up`](../../reference/analytics-events.md), with `by` `programs` (the read above) or `folder_version`
(the bot's own folder saved before its turn, which has [10 seconds](../bot-workspaces.md#versions)).
