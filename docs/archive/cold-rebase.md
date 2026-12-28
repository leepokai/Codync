---
description: Read when you ask why Codync folds changes into a chat with one rebase, or before you undo a decision about warm patches, the rebase or the live cache time.
status: built
updated: 2026-12-28
---

# Warm patch and rebase

**Now:** [agent prompt and cache](../architecture/agent-prompt-and-cache.md), with [how each change reaches a session](../features/context-and-memory/changes-in-a-session.md), [how long a cache lasts](../features/context-and-memory/cache-lifetime.md) and [what agents do by themselves while idle](../features/context-and-memory/agents-own-settings.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What held before this plan](#what-held-before-this-plan)
- [The rest of the plan](#the-rest-of-the-plan)

## Goal

A bot whose chat goes on for weeks stays current and cheap. What changes about it reaches the running session at once, without breaking the provider's prompt cache, and is folded into the session's opening at the moment that costs least. Reached when a change on a warm cache only appends, and one action, the same for every agent, brings a session up to date before its cache expires.

## Decided

The whole design was approved on 2026-12-20. Its long form: [design](cold-rebase/design.md).

### How changes reach a session

- 2026-12-19: A change to what a session opened with is appended while its cache is warm (a warm patch), and folded in later by one action (the rebase). Why: a change to the tools or the system prompt has the whole conversation behind it written again, while a note costs a few tokens; and nothing ever folded the notes back in, so a session of weeks carried all of them.
- 2026-12-19: A tool given while the cache is warm comes at once on an agent that loads tools behind its tool search, and at the rebase on one that sends them upfront. A connection the bot asked for comes at once on every agent. So was to be a tool the user turns on in answer to the bot's question, which isn't built. Why: on the first kind the cached prefix stays; on the second the new tool would break it; and a conversation that asked for a connection waits on it.
- 2026-12-20: On an agent that announces its new tools itself (Claude Code), Codync sends no patch for them. Why: the same news twice wastes tokens and can read as two changes.
- 2026-12-19: A tool the user took away, permissions and credentials apply now, even at the price of a cache write. Why: they are safety boundaries.
- 2026-12-19: An agent reopened while the cache is warm gets the servers its session opened with. Why: any drift, such as an edited `.mcp.json`, would otherwise land on that reopen and cost a write.
- 2026-12-20: A project server's own command is read from `.mcp.json` at a warm reopen, not recorded. Why: recording it could keep its secrets.
- 2026-12-20: A change waits only where a rebase can come. Anywhere else it applies now. Why: it would otherwise never arrive.

### The rebase

- 2026-12-19: One action and one condition for every agent: at rest, something to fold, and the cache about to expire or gone. It replaced a route for each agent and "rebuild only when cold". Why: a menu of routes is more code, more tests and more ways to be wrong; and one check on every change and message covers a sleeping computer, a busy bot and a restart without a separate fallback.
- 2026-12-19: The agent's own compaction runs first, with everything old unchanged, and only then the restart. Why: the summary then reads the history from the cache; after a restart with new servers it would pay full price for it.
- 2026-12-20: The sequence is fixed, with no "only if something changed" and no lossless reopen with a new system prompt, nor an exception for a short chat. Why: one path works on every agent, and before the cache expires it is cheap.
- 2026-12-20: `session/resume` goes before `session/load`. Why: Codync keeps its own transcript, so the replay `load` sends is wasted work.
- 2026-12-19: A rebase always rebuilds the prompt, and the agent's own compaction at its limit is not one. Why: not recorded. Replaced on 2026-12-20 by the next.
- 2026-12-20: Every compaction Codync starts is a rebase, the user's and the threshold's too. Why: writing tools and instructions once more is small next to the compaction, and it folds every waiting patch. Since 2.65.0 one [beside running work](../features/context-and-memory/compact-beside-work.md) isn't, as the stop would end that work.
- 2026-12-19: Memory alone never brings one. Why: a memory patch is a line that points at the files, and the bot reads them when it matters.
- 2026-12-19: The warm moment needs a cache of at least 30 minutes, and reads at most an hour of it. Why: a five-minute cache expires before it pays off, and a longer bound would hold a process.
- 2026-12-20: One that failed isn't tried again on the same inputs. Why: it would loop.
- 2026-12-20: An agent that can't reopen a session keeps its process after a compaction, and the condition doesn't run for it. Why: stopping it would lose the session.
- 2026-12-20: Codex's instructions stay in the first message, not in `developerInstructions`. Why: moving them would change where a live session's instructions live, and the replacing `<bot_profile>` carries the latest after each rebase anyway.
- 2026-12-20: For an agent with no compact command, Codync's recap opens the new session, in place of the `long` handoff card. Why: not recorded.

### The cache's time

- 2026-12-19: Kept for each session as two bounds, surely there until and surely gone after. Why: a stated minimum is not an end, and one guess could throw a warm cache away. An unknown end is never treated as cold.
- 2026-12-20: Codync doesn't ask Claude for a one-hour cache itself. Why: an hour's write costs 2× instead of 1.25× on every turn, to save one only after gaps the rebase already handles.
- 2026-12-23: Turns teach the time only by what holds whichever way an agent counts its tokens. Why: agents count a turn differently, and only its first model call shows the cache. Checked against 56 Codex turns after a pause: none of the four caches that were gone was taken for kept ([the signals](cold-rebase/live-ttl.md)).

### The settings

- 2026-12-19: *Compact while idle* is on by default, and switches the rebase's own trigger only. Why: not recorded. The user's compaction and the threshold's still rebase.
- 2026-12-19: The agents' own idle compaction stays off in Codync's launch. Why: it can't take the new prompt or servers, and would compact a session Codync is about to rebase.
- 2026-12-19: *Keep the cache warm*, the agents' own pings, is off by default. Why: each ping reads the whole prefix again, for a chat that may never go on.
- 2026-12-19: What the user set in the agent's own config wins, and shows read-only. Why: it is their choice, and Codync never edits their files.
- 2026-12-22: The user picks the idle time and the size, apart from *Summarize long chats*. Why: a long chat is cheap while its cache lasts, but one left until the cache goes is paid for whole again.

## Parts

| Part | State | Pull request |
|---|---|---|
| The two settings, on every client | built | #1307 |
| The live cache time, and the idle stop, idle compaction and rollover that go by it | built | #1331 |
| What *Compact while idle* says it runs; the agents' own kept off | built | #1338 |
| Warm patches, the warm reopen, tools by the agent and its cache | built | #1339 |
| The rebase | built | #1343 |
| A time and size of the user's own, each cache time with its source | built | #1497 |
| Compaction beside running work | built | #1562 |

What each phase built, and how it was checked: [phases](cold-rebase/phases.md).

## Open decisions

None.

## Not doing

- Keep-warm pings by Codync: rejected with the [idle stop](../plans/idle-and-prompt-cache.md#options).
- A rebase of threads and group chats: their sessions are their own, and [append-only](../architecture/prompt-format.md#append-only).
- Making the agent's own compaction at its limit a rebase: it runs in the middle of a turn, inside an agent that can't be restarted then.
- MCP servers for Cline and Cortex Code, which ignore those a client sends: a gap of its own, on [Cline's](../upstream-agents/cline.md) and [Cortex Code's](../upstream-agents/cortex-code.md) page.
- A run in the cloud that checks each agent's way to turn its pings off: planned with the switches, not built. Those routes stand on the agents' source and on unit tests.
- The `rebase` scenario on every agent of the upstream check: planned, but it runs on Claude Code and Codex only.

## What held before this plan

What this plan started from (the rebase changed the last two points); Codync already kept much of a session
append-only:

- **Instructions are frozen per session.** `context::resolve` renders a session's instructions once and stores them.
  Profile changes go out as `<agent_profile_update>`, memory changes as `<memory_update>`, the shared-memory switch as
  one line, and paragraphs a frozen prompt predates as `codync_note kind="instructions"`. Claude gets the same frozen
  prompt back when its stopped agent reopens the session, and the measured cache reads show it holds
  ([measured](../plans/idle-and-prompt-cache.md#measured-does-a-reopened-session-read-the-cache)).
- **The tool list is not frozen.** Every reopen sends `mcp_servers()` as it is now. Many settings set
  `restart_before_turn`, so the agent stops and reopens its session with a new server set before its next turn,
  warm cache or not ([scenarios](cold-rebase/scenarios.md)).
- **Nothing ever folds the patches back in.** A session that lives for weeks (a chat, with compactions) carries every
  patch since it opened. Only a new session gets a fresh opening: *New session*, a rollover, a model, folder or agent
  change.
- **Idle compaction and the folding-in are two things.** Idle compaction summarizes a large idle chat before its cache
  expires, but keeps the instructions and servers the session opened with; only a new session gets a fresh opening.

One finding from this research: Claude Code keeps the system prompt it recorded on a session's first request, also
after `--resume`. A new `--append-system-prompt` takes effect only after a compaction or in a new conversation
([prompt caching: resuming a session](https://code.claude.com/docs/en/prompt-caching)). By those docs, the re-render
`context::invalidate` asks for (after the move from the old memory) wouldn't reach a resumed Claude session, while
`mark_applied` records it as applied and resets `announced`, dropping a profile change that session hadn't heard.
The rebase needs no answer to that: Claude Code switches to the current prompt after a compaction, which is what the
rebase runs, and `mark_applied` is set only then.

## The rest of the plan

- [Design](cold-rebase/design.md): the words, the rule, at rest, the warm patch and the sequence.
- [Every scenario](cold-rebase/scenarios.md): 31 changes, before and as decided.
- [Every agent](cold-rebase/every-agent.md): how each compacts, takes servers on a reopen and tells its cache time.
- [The live TTL](cold-rebase/live-ttl.md): its record, the signals found, and who reads it.
- [The two settings](cold-rebase/settings.md), agent by agent.
- [The phases](cold-rebase/phases.md): what each built, the analytics and the checks.
