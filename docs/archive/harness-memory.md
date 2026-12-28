---
description: Read before you change whether an agent's own memory runs beside Codync's or instead of it, for what was decided and what was left out.
status: built
updated: 2026-12-28
---

# Harness memory

**Now:** [context and memory](../features/context-and-memory.md#memory-hostsrcchatmemory-crate-hostcratesmemory).

## Goal

A coding agent (the harness) can keep a memory of its own beside the one Codync keeps for the bot. A bot starts with
one memory, Codync's, which the user can see and edit in the app. A user who wants the harness's memory, for example
to share one between a bot and their own Claude Code sessions, can keep it on beside Codync's, or use it alone.

## Decided

- 2026-10-19: Every bot runs with its harness's own memory off where Codync can turn it off, project folders included
  (until 2.18 a project bot kept Claude Code's). Project knowledge goes in the bot's own notes, and into `CLAUDE.md`
  or `AGENTS.md` only when the user asks. Why: memory is bot-based; the harness's notes overlapped Codync's memory of
  the person and ran outside Codync's rules ([bot memory](../design/bot-memory.md#claude-codes-own-memory)).
- 2026-10-19: The user can keep the harness's memory on, per bot, with an info button beside the switch. Why: it can
  be shared with their own sessions in the terminal, but the bot may remember things twice, the two can disagree, and
  forgetting something in Codync doesn't reach it.
- 2026-10-19: The switch is offered only where Codync controls the memory (`own_memory::switchable`): Claude Code,
  Copilot and CodeBuddy in any folder, WorkBuddy since it was added, Qwen Code only in the bot's own workspace. Why:
  Qwen Code's switch is a file in the folder, and a project folder's files are the user's; Gemini CLI, Kilo Code, Kiro
  and Hermes Agent have no switch Codync can use.
- 2026-10-19: Kept on, the harness sets its memory itself (Claude Code's auto-dream too), and Claude Code's
  `MEMORY.md` shows read-only in the app. Why: it is the user's choice, and the notes must not be unseen.
- 2026-10-24: For Gemini CLI and Hermes Agent the memory screen says "Shared" in place of a switch. Why: each keeps one
  memory for all its sessions (Gemini CLI's is `~/.gemini/GEMINI.md`), not one per bot. This answered an open question.
- 2026-12-07: A second switch, "Codync's memory", lets the harness's be the bot's only one. Why: some users prefer the
  harness's memory alone.
- 2026-12-07: That switch is offered only while the harness's memory is on, and Codync's comes back on when the
  harness's goes off or the bot moves to a harness without one (`own_memory::settle`). Why: a bot is never left with
  none.
- 2026-12-07: Nothing is deleted when Codync's memory goes off. Why: turning it back on brings it back.
- 2026-12-07: Turning on whichever leaves both memories on asks first, on every client. Why: things are remembered
  twice, the two can disagree, both take context, and Codync's edits don't reach the harness's.
- 2026-12-07: "Remember things about you" holds for either memory: with Codync's off the instructions still carry its
  work-only line. Why: the harness's own memory is then told the same.
- 2026-12-07: A switch keeps the session where the agent can resume it and tells the open sessions what changed; the
  first draft had started a fresh conversation. Why: not recorded. Since 2026-12-20 a change waits for the rebase
  where one can come ([changes in a session](../features/context-and-memory/changes-in-a-session.md)).

## Parts

| Part | State | Pull request |
|---|---|---|
| The harness's memory kept on beside Codync's, 2.19.0 | built | `20509f8c3f` |
| The shared memory of Gemini CLI and Hermes Agent explained, 2.25.0 | built | `0da4eafb86` |
| Codync's memory off, the harness's alone, on every client, 2.58.3 | built | `09de455f33` |
| Asking before both are on | built | `573a819802` |

## Open decisions

None.

## Not doing

- Keeping `search_history` alone while Codync's memory is off: the whole `memory` server goes. Why: not recorded.
- A fresh conversation on the switch: the session is resumed instead.
- Moving dreaming's bookmark past the time Codync's memory was off. Why: not recorded.
- Offering the choice for Codex when the user's own config has its memories on (they are off unless the user turns
  them on there). An open question of the first draft that nobody took up.

## What each choice means

| | Codync's memory (default) | The harness's memory only |
|---|---|---|
| Memory in the instructions and `<warm_patch kind="memory">` notices | Yes | None, including "About you" |
| Memory tools (the `memory` MCP server) | All | None; a stray call is refused |
| Memory folders in `additionalDirectories` | Yes | No |
| Dreaming and the daily time review | Yes | Skipped |
| Memory screen | The whole of it | The same, with a line on what the bot uses; the plan had it read-only, but the apps let the user edit the files there too |

On the wire, additive: a bot carries `harnessMemory` (bool, `null` without a switch) and `codyncMemory`; `updateBot`
takes both, and an edit to another harness turns the first off.
