---
description: Read before you change how Codync learns how long a chat's prompt cache lasts, or when a chat is compacted, stopped or started over at the wrong time.
---
# How long a session's prompt cache lasts

No provider has an API to ask. Codync keeps what it knows for each session (`codync_mem::cache_ttl::CacheTtl`, in `kv` as `cache.<bot>.<session>`), since a chat, a thread and a group chat each have a prefix of their own. Time counts from the end of the session's last turn.

## Two bounds

- `warm_for`: until then the cache is certainly still there.
- `cold_after`: from then on it is certainly gone. Unknown where nothing bounds it, and never guessed: a guess could throw a warm cache away.

A source that says the time outright makes both the same. A provider's stated minimum sets `warm_for`, its longest life `cold_after`. With nothing known, `warm_for` is five minutes, the least any provider keeps a cache.

## Who says it

The first of these that says something counts (`Source`, in this order). Each is a module in `host/src/agent/bot/cache_ttl/`, and [prompt caches](../../reference/prompt-caches.md#what-decides-a-chats-values) has what the apps say for each:

1. **`usage`** (`reported.rs`): what the provider said of a write, as the agent passes it on.
   - Claude Code tells with each turn what it wrote for five minutes and for an hour (`cache_creation`, which Codync's adapter hands on as `usage._meta.cacheWrites`). An hour counts when anything went there: its subagents, compaction and titles write five-minute entries.
   - GitHub Copilot tells it of each model call, to a client that asks for its events (`assistant.usage`, `host/crates/agent/src/acp/copilot.rs`). Only the conversation's own calls are read, not a subagent's or a summary's.
2. **`limits`** (`reported.rs`): the account's state. Claude Code's `isUsingOverage` means five minutes at once, before a turn's usage confirms it.
3. **`setting`** (`setting.rs`): Claude Code's environment variables. A time that depends on the model the user picked (pi's `PI_CACHE_RETENTION`, Qwen Code's `cacheRetention`, OpenCode's `cache.ttl`) isn't read: turns show it.
4. **`observed`** (`observed.rs`): [what a turn after a pause showed](#what-a-turn-after-a-pause-shows).
5. **`default`**: what the provider states for the agent, its sign-in and its model ([prompt caches](../../reference/prompt-caches.md)). Looked up each time, never kept, so a new release's facts hold at once.
6. **`unknown`**.

An agent whose own [keep-warm pings](agents-own-settings.md#keep-warm-pings) are on starts with no `cold_after`: its cache outlives what the provider states, and only its turns tell how long. A rebase forgets the record, as the prefix is new.

## What a turn after a pause shows

Only a turn's first model call shows whether the context was still cached, as each later one reads what the one before it wrote. Few agents tell their calls apart, and they count a turn's tokens in different ways: all its calls, the last one alone, or the session so far, with the cached tokens beside the input or within it. So a turn counts only for what holds whichever way its agent counts:

- **Still there** raises `warm_for` to the pause. All the turn sent uncached is at most a quarter of what the chat held before it (or of what it sent, where the agent dropped some), and that was 50K or more. A bot's chats and threads send the same instructions and tools and keep those cached for each other, so a smaller share, or a smaller chat, may only have found that.
- **Gone** lowers `cold_after` to the pause. The turn read nothing, on the same prefix as the last turn, from an agent that has counted its cache before (some say zero without knowing), after a pause longer than `warm_for`.
- A turn that used a tool shows either only when its tokens come to at least one and a half times the chat's context, so that they surely take in the first call.
- Where the agent tells its calls apart (Copilot), the first call alone is read.

These teach nothing: a session's first turn, the first after a compaction (the compaction's own call read the cache in between), and a cold one after a turn that told nothing of what it sent, since nobody knows when the model was last called then.

The prefix is a fingerprint of the session's instructions, model and options, fast mode, tool settings and compactions, never the text itself.

## Who goes by it

They read the bounds, never the source.

| What | Reads |
|---|---|
| The recommended time of a [rebase](../../architecture/agent-prompt-and-cache.md#7-when-the-rebase-runs-one-condition) | `warm_for` less five minutes, where it is at least 30 minutes and read as an hour at most, until `cold_after`. Else `cold_after`, as the user comes back |
| Whether a [change may wait](changes-in-a-session.md#later) | That time, when it comes within the hour |
| From when on one that waited may come | `cold_after` where that is within the hour, else `warm_for`, read as an hour at most. In a thread or group chat `cold_after` |
| The [idle stop](../../architecture/conversation-runtime.md) of a bot's own agent | `warm_for` plus five minutes, read as an hour at most, and only where it is exact or observed. A provider's minimum never holds a process. Claude's agent stops after 10 minutes whatever the time, as a reopened session reads the cache (`Adapter::resume_reads_cache`) |
| Starting a cold conversation over with a handoff card | `cold_after` |

## Seeing it

- `turn usage` in `host.log`: `cached_read`, `cached_write`, `life_min` (`warm_for`) and `source`.
- PostHog `turn_finished`, in the bot's own chat: `cache_ttl_source`, `cache_warm_minutes`, `cache_cold_minutes`.
- Tests: the modules' own, on recorded usage, and `cache-time` of the [upstream check](../../guides/test-stack/upstream-agents.md) on the real Claude Code and Copilot. The scripted model there keeps no cache, so what a turn reads after a pause isn't seen in a run.
- Unverified: that `isUsingOverage` lines up exactly with the five-minute cache, and whether Claude Code's turn usage counts its subagents' calls.
