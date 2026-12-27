---
description: Read before you change when an idle agent stops, or when you ask what a stop or a rebase costs in prompt cache.
---

# Idle stop and the prompt cache

**Status: partly built** (2026-12-03): a bot's own agent stops by its prompt cache, counted from the last turn's end,
and the rebase runs before the cache expires, starting a stopped agent for it ([recommendation](#recommendation) 1,
2 and 4, below).
Threads' grace, a field for whether the first turn after a reopen read the cache, and the other agents'
measurements are still proposed. The owner
asked (2026-12-03) to redesign the fixed 30-minute idle stop around how long each model provider keeps a prompt
cached. The TTL read per turn and per session, which this stop keys off, and the rebase that replaced idle
compaction (run at rest, before the cache expires), are in [warm patch and rebase](cold-rebase.md).

## Contents

- [What ran before](#what-ran-before)
- [The problem](#the-problem)
- [Two costs, kept apart](#two-costs-kept-apart)
- [Provider cache lifetimes](#provider-cache-lifetimes)
- [Options](#options)
- [Measured: does a reopened session read the cache?](#measured-does-a-reopened-session-read-the-cache)
- [Built](#built)
- [Recommendation](#recommendation)
- [Interactions](#interactions)
- [Open questions](#open-questions)

## What ran before

This section describes the design before 2026-12-03; what changed is under [Built](#built).

- **Bots** (`host/src/agent/bot/lifecycle.rs`): a session unused for `IDLE` (30 minutes, every agent) is closed, and
  once every session is idle the agent stops with everything it started (`Retired::Idle`). The check runs at most
  once a minute (`CHECK_EVERY`) and only while nothing runs, waits or is queued. The next message starts the agent
  again and reopens the session (`session/load` or `session/resume`).
- **Threads and routine runs** (`release_spent`): the session is spent when the task ends. With no other session
  open the agent stops right away (`Retired::RoutineFinished`); otherwise the session closes, or, when the agent
  can't close one (Cursor), the agent stops once nothing runs or waits (`Retired::SessionNotClosed`).
- **What keeps an agent**: an agent that can't reopen sessions, and one with detached background work
  (`background_work.rs`, a dev server from the shell tool, …) are never stopped.
- **The rule's prose**: the *Agent processes* bullet in [conversation runtime](../architecture/conversation-runtime.md).

The host already knows each bot's cache life, for compaction, not for this:

- `CacheLife` (`host/crates/memory/src/compaction.rs`) is `FiveMinutes` or `OneHour`.
- `Actor::cache_life` (`agent/bot/compaction.rs`) reads it from `cache.life.<bot>`, learned from turns that came
  6–55 minutes after the previous one (`CacheLife::observed`: most of the input read from cache means an hour).
  Until then it guesses: an hour for Claude on a subscription, five minutes otherwise.
- Every turn logs its cached reads and writes (`turn usage` in `host.log`).
- Idle compaction (`while_idle`) runs five minutes before a one-hour cache expires, on a conversation over 100k.
  At 55 minutes the agent stopped 25 minutes earlier, so that compaction starts the agent again just to compact.

## The problem

One 30-minute timer for every agent ignores the cache it is meant to protect:

- **Past the TTL, staying up buys nothing for the cache.** A five-minute cache (Claude on an API key or past the
  plan's included usage, Kimi, Qwen) is cold 25 minutes before the agent stops. Those 25 minutes hold the agent's
  process and every MCP server it started (not measured per agent yet) for no saving on the next message.
- **Stopping inside the TTL can waste a warm cache, if a resume changes the prefix.** A one-hour cache (Claude on a
  subscription) is still warm for 30 minutes after the stop. If the resumed session sends the same prefix, the next
  message reads the cache anyway and stopping cost only the relaunch (seconds). If it doesn't (below), that message
  pays a full cache write of the whole context, 2× input on a one-hour entry.
- **Threads stop the moment their task ends.** A follow-up a minute later relaunches the agent and reopens the
  session: the relaunch is paid every time, and the cache only if the prefix holds.

## Two costs, kept apart

| Cost | Paid by | Depends on |
|---|---|---|
| **Process and session lifetime**: the agent's RAM, its MCP servers, file watchers, a login profile held | the computer | how long the agent runs |
| **Cache warmth**: the next call reads the prefix (0.05× input on Claude Opus and Sonnet 5.5 and 5.6, [other Claude models](../architecture/agent-prompt-and-cache.md#1-how-a-turn-reaches-the-model); ≈0.1× elsewhere) instead of writing it again (1.25×–2× on Anthropic, 1.25×–2.5× on OpenAI's GPT-5.6+, free on earlier OpenAI models) | the user's tokens or plan limits | time since the last call to the provider, and whether the prefix is byte-identical |

The provider's cache is keyed by the request's prefix, not by our process. A stopped agent doesn't drop the cache;
it only matters for the cache if **restarting and resuming sends a different prefix**. That is the question this
design turns on:

- **Claude Code** (via the ACP adapter, `session/load` → the SDK's `resume`) is designed to keep the prefix: it
  records the system prompt on a session's first request and every later request, after `--resume` too, sends that
  recorded prompt; the date was moved out of the system prompt (2.1.42), and on resume it resends the conversation
  with the tool definitions as recorded ([prompt caching](https://code.claude.com/docs/en/prompt-caching),
  [CLI reference](https://code.claude.com/docs/en/cli-reference), checked 2026-12-03). Its changelog shows that
  breaking regularly: 2.1.90, 2.1.97, 2.1.248, 2.1.267, 2.1.277, 2.1.281 and 2.1.334 each fixed a resume that missed
  the cache. Not documented: whether the git-status snapshot is reused on resume, and whether the SDK's `resume`
  behaves exactly like the CLI's. So for Claude the intent is "stopping doesn't cost the cache", to be confirmed on
  the adapter Codync runs (open question 1).
- **Codync's own part** is built to hold: the opening is frozen per session and memory changes arrive as a
  `<warm_patch kind="memory">` on the next message ([context and memory](../features/context-and-memory.md)), so a resume
  doesn't change what Codync put in the prefix.
- **Codex** keeps its own rollout and resends it on resume; whether the instructions it rebuilds match byte for byte
  is unknown.
- **Other agents**: unknown. An agent that can't reopen sessions isn't stopped, so the question doesn't arise.

If resume keeps the prefix, the idle stop is a pure resource decision and can be much shorter than the cache life.
If it doesn't, stopping inside the TTL throws the cache away and the timer should outlast it.

## Provider cache lifetimes

What each provider says of its cache (how long it keeps one, whether a read starts the time again, what a read and a
write cost) and what each agent asks for are kept in one file the host reads too, each with its source, the words
quoted from it and the day they were read: [prompt caches](../reference/prompt-caches.md). What it means for the idle
stop:

- **Five minutes, started again by a read**: Claude with an API key, on usage credits, on another cloud, and through
  most other agents; Kimi's API; Qwen's explicit cache. That's where the timer matters most.
- **An hour**: Claude Code on a Claude plan, within its included usage. Its life depends on the sign-in *and* on
  whether that usage is used up, which the host learns from turns better than it can guess.
- **At least 30 minutes**: OpenAI's current models, 24 hours at most. Codex on a ChatGPT sign-in has no stated time;
  its own logs show the same.
- **Up to a day, best effort**: Gemini, and OpenAI's older models.
- **Not stated**: the rest. The host learns the life from turns, or doesn't know it.

`CacheTtl`'s two bounds (surely there until, surely gone after) describe all of these; `CacheLife`'s two values, five
minutes and an hour, didn't.

## Options

1. **Per-agent idle derived from the cache life.** `IDLE = cache_life + margin`, from the `CacheLife` the host
   already learns per bot: about 5–10 minutes for a five-minute cache, about 65 minutes for an hour. Releases
   resources sooner where the cache is short, keeps them where it's long. Costs a longer hold on subscription Claude
   bots (65 instead of 30 minutes) and depends on the cache-life guess being right for agents it hasn't learned yet.
2. **Stop just after the TTL, from the last call, not the last message.** Same as 1, but timed from the end of the
   last turn (the last provider call), which is what the TTL counts from. More precise; the difference is a turn's
   length.
3. **Stop early when resume keeps the prefix.** If measurement shows an agent's resume sends the same prefix, its
   idle stop needs no cache margin at all: stop after a short idle (say 5–10 minutes) for every cache life, and let
   the cache carry the next message. This is the best outcome for resources and costs nothing in tokens; it depends
   entirely on open question 1 and must be re-checked when an agent's prompt changes (an upstream bug row when it
   breaks).
4. **Per-bot override.** A setting on the bot (stop after: auto / N minutes / never), for a bot the user talks to in
   bursts or one on a tight machine. Cheap to add on top of any option; *auto* is the default and the only one most
   users see.
5. **Keep-warm pings.** Send a tiny request before the TTL runs out to refresh the cache. Rejected:
   - every ping is a real call on the user's tokens or plan limits, and re-reads the whole cached prefix (10k–100k+
     tokens, at 0.05× input on Claude Opus and Sonnet 5.5 and 5.6);
   - on a five-minute cache, an hour of pings every 4.5 minutes re-reads the context about 13 times. At 0.05× that is
     ≈0.65×, half of the one 1.25× write it saves, and only if the user does come back; after about 25 pings, under
     two hours, it costs more than the write (at 0.1× within the hour). Price alone no longer rules out a short stretch
     of pings; the reasons below, and an idle compaction costing less than about eight pings
     ([keep-warm pings](../architecture/agent-prompt-and-cache.md#8-idle-compaction-is-the-rebase)), do. A wait of hours
     for background work is [compacted beside it](../features/context-and-memory/compact-beside-work.md) instead;
   - Gemini says outright that keep-alive requests don't guarantee a prefix stays cached;
   - it is a turn the user didn't ask for, in the user's transcript and the agent's session (or a side channel the
     agent doesn't have);
   - it keeps the process up too, defeating the resource half.
   OpenCode now ships such pings; a bot running OpenCode with them on would spend the user's tokens while idle, so
   the host leaves them off (open question 6).
6. **Threads: a short grace period instead of stopping at done.** Keep a thread's agent for a few minutes after its
   task ends, so the follow-up the user often sends right after reading the result lands on a live agent. The grace
   is capped by the cache life (no point holding past it) and skipped for routine runs on a schedule (nobody follows
   up a routine run). A bot on a short schedule keeps today's behavior.

## Measured: does a reopened session read the cache?

From Codync Dev's own `host.log` (2026-10-09 to 2026-12-03, `turn usage` lines), pairing each bot's first turn
after its agent stopped (`stopping the agent`) or the host started with the turn before it.
A turn's `cached_read` adds up every model call in it, so a cold turn shows as a **write the size of the context**,
a warm one as a write the size of the new message.

- **Claude Code** (claude-agent-acp, bots on a subscription, one-hour cache): 12 of 12 first turns after an idle stop
  (30 minutes) and a `session/load` in a new process, 31–60 minutes after the previous turn, read the cache: they
  wrote 0.8k–31k tokens against 256k–862k read (0.3–3.6 %), as a turn in a running agent does (a host restart 4.5
  minutes in: 16k written, 456k read). Past an hour every one was cold, as the TTL says: 47k–365k written, the
  whole context (65.8 minutes: 358k written). So Claude's resume keeps the prefix: built as option 3.
- **Codex** (codex-acp, one small test bot, October, hosts 2.22–2.25 before the [agent shim](../architecture/agent-shim.md),
  so each host start restarted it): 6 of 6 first turns 4–107 minutes after the previous one read the cache (48k–141k
  read, 380–1,231 uncached), and one 345 minutes later too (OpenAI's longer retention); 768 and 1,501 minutes later
  were cold. Consistent with a resume that keeps the prefix, but too few and too small to build on: a follow-up.
- **OpenCode, Antigravity**: a few host-start samples, mostly days apart; nothing to conclude.

## Built

- **Idle stop by cache** (`agent/bot/lifecycle.rs`, `idle_stop`): a bot's own agent stops once every session sat
  unused, from its last turn's end, for: 10 minutes when its reopened session reads the cache
  (`codync_agent::acp::Adapter::resume_reads_cache`, Claude only so far; `IdleTimer::ResumeWarm`); else its cache
  TTL's lower bound plus 5 minutes, that bound capped at an hour (the live TTL, `codync_mem::cache_ttl::CacheTtl`,
  when it is exact or learned: [live TTL](cold-rebase.md#live-ttl); `IdleTimer::CacheLife`); else 30 minutes (`IdleTimer::Fixed`, also every thread's agent). Every hold stays: nothing
  runs, waits or is queued, sessions that can't reopen, background work, detached or reported. Reported work that ends
  restarts the count, and a thread whose task still works at its stop, in no phase, is asked for its report instead
  ([phases](../features/work.md#phases-and-whose-move-it-is)). `CODYNC_IDLE_STOP_SECS` shortens the fixed 30
  minutes (and checks every second) for tests.
- **The rebase instead of compacting before stopping** (`agent/bot/rebase.rs`, [warm patch and rebase](cold-rebase.md#the-rule)):
  the idle tick checks the rebase condition before the stop (the cache five minutes from its lower bound's end, at
  most an hour, or past its upper bound, or the bot's own idle time come; something to fold). The agent no longer waits past its stop for it: one
  already stopped is started for the rebase, which stops it again itself, and the next message reopens the session
  with the latest instructions and servers. *Built in phase 5 of that plan; it replaced "compact before stopping"
  (`idle_compaction_ahead`), which held the agent past its stop for an idle compaction.* Compacting at the
  10-minute stop instead was rejected: the cache still has 50 minutes and a reopen reads it, so the lossy summary
  would save nothing.
- **Adopted agents** (`agent/bot/adopt.rs`): an agent the next host takes over keeps its last turn's end as its last
  use and start, so a host restart doesn't give it a new wait.
- **Analytics**: `agent_retired` with `reason: idle` carries `timer` and `idle_minutes`.

## Recommendation

1. **Measured** for Claude and Codex ([measured](#measured-does-a-reopened-session-read-the-cache)), written into
   [Claude Code](../upstream-agents/claude-code.md) and [Codex](../upstream-agents/codex.md).
   Left: OpenCode, Gemini, Copilot, Cursor, and Claude on an API key.
2. **Built** for bots' own agents ([built](#built)): `cache_life + 5 minutes` from the last turn's end (options 1 + 2),
   and 10 minutes for Claude, whose resume keeps the prefix (option 3). Left: turning `resume_reads_cache` on for
   Codex once more and larger sessions show the same.
3. **Threads** get a grace of `min(cache_life, 10 minutes)` after done (option 6); routine runs keep stopping at done. Now part of
   [thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md#idle-stop-detach-and-kill), which also limits the
   30-minute idle stop for working threads to those waiting on an answer (`awaiting`).
4. **Built**, then replaced by the rebase ([built](#built)): it first kept an agent with an idle compaction coming
   inside the cache life; the rebase now starts a stopped agent for itself, since it stops the agent anyway.
5. **No keep-warm pings.** A per-bot override (option 4) only if users ask for it.
6. Analytics: `agent_retired` carries the `timer` and `idle_minutes` it stopped under (built). Still proposed: a
   field on the first turn after a reopen saying whether it read the cache, so a PostHog chart shows cold resumes per
   agent. Until then the 10-minute stop for Claude is a known risk: a Claude Code release that changes the resumed
   prefix makes every next message after it cold, and only `turn usage` in `host.log` shows it
   ([Claude Code](../upstream-agents/claude-code.md#prompt-cache-across-a-reopen)).

## Interactions

- **Agents that outlive a host restart** ([agent shim](../architecture/agent-shim.md)): built, an adopted agent's
  session keeps its last turn's end (`adopt.rs`), so a host restart doesn't push its idle stop back. This design
  doesn't depend on the shim: without it a host restart stops the agent anyway.
- **Background work** keeps an agent regardless of the timer, as today.
- **OpenCode 2.x** drops Codync's MCP servers after an idle hour (`Retired::ServersLost`); a timer over an hour on
  OpenCode would meet that first.
- **Codex** keeps a closed session's MCP servers until the agent stops, so on Codex only the agent stop gives
  resources back; a longer timer costs more there than elsewhere.

## Open questions

1. Does each agent's resume (`session/load` / `session/resume` in a new process) send the same prefix? Claude Code
   (subscription and API key), Codex, OpenCode, Gemini, Copilot. Measure with `turn usage` within the TTL.
2. *Answered* for every agent with a route in [prompt caches](../reference/prompt-caches.md) (its `agents`); the
   others don't document theirs.
3. *Answered*: `CacheTtl` keeps two bounds in place of `CacheLife`'s two values.
4. How long should a thread's grace be? Needs data on how soon follow-ups come after a thread's done.
5. Is the memory a stopped agent frees worth a cold message on machines with plenty of RAM? A per-computer default
   (laptop vs. cloud computer) may beat one rule.
6. *Answered*: OpenCode's cache warming is off by default, and Codync turns it on only for a bot whose *Keep the cache
   warm* is on. An agent whose pings are on counts as having no longest life.
7. Should Codync set Claude Code's TTL itself (`CLAUDE_CODE_PROMPT_CACHE_TTL=1h`) for API-key bots that are used in
   bursts, so the timer and the cache agree? 2× writes instead of 1.25×: worth it only when a bot's gaps are mostly
   5–60 minutes.
