---
description: Read before you change whether an agent's own memory runs beside Codync's or instead of it.
---

# Harness memory

Status: the switch that keeps a harness's own memory on **beside** Codync's shipped in 2.19.0; turning Codync's
off so the harness's is the bot's only memory (`codyncMemory`, data kept) shipped in 2.58.3. Current behavior:
[context and memory](../features/context-and-memory.md#memory-hostsrcchatmemory-crate-hostcratesmemory).

## Shipped: keep the harness's memory on (2.19.0)

- Every bot runs with its harness's own memory off where Codync can turn it off, project folders included (until
  2.18 a project bot kept Claude Code's). Project knowledge goes in the bot's own notes, and into `CLAUDE.md` or
  `AGENTS.md` only when the user asks.
- The memory screen's "This bot" section has a switch, "Claude Code's own memory", with an info button: it keeps
  notes apart from Codync's; with both on the bot may remember things twice and the two can disagree; forgetting
  something in Codync doesn't reach it; where to read it. The terminal asks the same on `m` before turning it on.
- Offered where Codync controls it (`own_memory::switchable`): Claude Code, Copilot, CodeBuddy and WorkBuddy in any folder,
  Qwen Code only in the bot's own workspace (its switch is a file in the folder, and a project folder's files are
  the user's). Gemini CLI, Kilo Code, Kiro and Hermes Agent have no switch Codync can use.
- Kept on, the harness sets its memory itself (Claude Code's auto-dream too); Claude Code's `MEMORY.md` shows
  read-only in a "Claude Code" section. Changing it restarts the agent, which resumes its session where it can.
- Wire, additive: bots carry `harnessMemory` (bool, `null` without a switch); `updateBot` takes it, and an edit
  to another harness turns it off (`own_memory::settle`).

## Shipped: the harness's memory instead of Codync's (2.58.3)

For users who prefer the harness's memory alone (to share one memory between a bot and their own Claude Code
sessions, say), "This bot" has a second switch, "Codync's memory" (`codyncMemory`), beside the harness's:

| | Codync's memory (default) | The harness's memory only |
|---|---|---|
| Memory in the instructions and `<warm_patch kind="memory">` notices | Yes | None, including "About you" |
| Memory tools (the `memory` MCP server) | All | None; a stray call is refused |
| Memory folders in `additionalDirectories` | Yes | No |
| Dreaming and the daily time review | Yes | Skipped |
| Memory screen | As today | The same, read-only, with a line on what the bot uses |

- **Offered only while the harness's memory is on** (`own_memory::settle` turns Codync's back on otherwise), so a
  bot is never left with none; a bot moved to a harness without one goes back to Codync's.
- **Switching restarts the agent** before its next turn (it resumes its session where it can) and tells the open
  sessions what changed.
- **Nothing is deleted.** Codync's memory files stay; turning it back on brings them back.
- **Both on asks first.** Turning on whichever leaves both memories on asks in a dialog on every client (remembered
  twice, they can disagree, both take context, Codync's edits don't reach the harness's); while both are on a line
  under "Codync's memory" says so.
- **"Remember things about you" holds for either.** With Codync's memory off the instructions still carry its
  work-only line (`chat::memory::work_only`), so the harness's own memory is told the same.

Not done from the first draft: keeping `search_history` alone (the whole server goes), a fresh conversation on the
switch, and moving dreaming's bookmark past the time without it.

## Open questions

- Gemini CLI's memory is one global `~/.gemini/GEMINI.md` shared by every Gemini session, not per bot. Since 2.25.0
  the memory screen says so for Gemini CLI and Hermes Agent ("Shared" with an info button,
  [context and memory](../features/context-and-memory.md)).
- Codex's memories are off unless the user turns them on in their own config. Offer the choice when that config
  has them on.
