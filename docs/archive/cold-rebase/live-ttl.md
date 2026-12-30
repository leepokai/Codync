---
description: Read when you ask how the live cache lifetime was designed, and which signal of it was found for which agent.
---
# The live TTL, as designed

As designed on 2026-12-19 and corrected until 2026-12-23. How it works now: [cache lifetime](../../features/context-and-memory/cache-lifetime.md).

The rule, the idle stop, idle compaction and rollover all key off one per-session record, kept in `kv` as
`cache.<bot>.<session>`:

- `warm_for` and `cold_after`: two bounds, not one value. The cache is certainly still there until `last_call +
  warm_for`, and certainly gone after `last_call + cold_after`. An exact signal makes them equal (Claude's usage: 5
  minutes or an hour). A provider default is a lower bound only (OpenAI GPT-5.6+: at least 30 minutes, and the idle
  plan measured Codex reading the cache after 107 and 345 minutes), so it sets `warm_for` and leaves `cold_after` at
  the provider's longest (24 hours). Turns tighten both, where they surely show it (signal 4): one that found its
  context still cached after a gap raises `warm_for` to that gap, and one that found none of it lowers `cold_after` to
  it, if its prefix was the one the last turn sent (no rebase, tool, server, model or compaction change in between, by
  the session's prefix fingerprint): a changed prefix writes in full whatever the TTL;
- `source` (**built**, `codync_mem::cache_ttl::Source`): who says so, the most exact first. `usage` (the turn's own
  usage, or one of its model calls, says what it wrote), `limits` (the account's state says), `setting` (Claude Code's `FORCE_PROMPT_CACHING_5M`,
  `CLAUDE_CODE_PROMPT_CACHE_TTL`, `ENABLE_PROMPT_CACHING_1H`; pi's `PI_CACHE_RETENTION`, Qwen's `cacheRetention` and
  OpenCode's `cache.ttl` depend on the model the user picked, and Codex's `prompt_cache_ttl` is internal, set by
  nothing, so those are learned from turns instead), `observed` (learned from turns), `default` (what the provider
  states for the agent, its sign-in and its model, its longest as `cold_after`:
  [prompt caches](../../reference/prompt-caches.md); looked up anew each time, never kept), or `unknown`. Each is a module
  of its own in `host/src/agent/bot/cache_ttl/`, and what reads the record reads the bounds, never the source;
- `last_call`: the end of the session's last model call (its last turn's end), which a hit or write refreshes.

The expiry the [words](design.md#words) name is `last_call + cold_after`: past it, the cache is gone. Per session, not per bot, since a thread, a group chat and the chat each have their own
prefix. Each signal, best first:

1. **What the provider said of a write**, as the agent passes it on. Claude Code's `result.usage.cache_creation` splits what a turn wrote by TTL
   (`ephemeral_5m_input_tokens`, `ephemeral_1h_input_tokens`): seen in Codync's own fixture
   (`host/crates/agent/src/native/fixtures/claude-2.1.337-tool-permission.jsonl`), and also per model in
   `modelUsage` (`cacheCreationEphemeral5mInputTokens`, `…1hInputTokens`). Codync's adapter passes them on as ACP
   `usage._meta.cacheWrites` (`{"5m": n, "1h": n}`, `native/claude/session.rs` `usage`). The host reads an hour when the
   hour bucket is above zero, else five minutes when the five-minute bucket is. Subagents, compaction, titles and the
   results of Anthropic's own tools write five-minute entries, so the hour bucket decides (unverified: whether
   `result.usage` sums subagent calls; `modelUsage` per model settles it either way).
   GitHub Copilot tells of each model call as it ends, to a client that asks for its raw events
   (`clientCapabilities._meta`, `github.com/copilot`: `events`): `assistant.usage` has `cachePolicyTtlSeconds` after a
   write whose time the provider named, and `cacheExpiresAt`, until when the cache lasts, which its docs name and no
   run has shown. Codync asks every agent for them (another ignores the key) and reads only the conversation's own
   calls, not a subagent's (`host/crates/agent/src/acp/copilot.rs`). The upstream check's `cache-time` scenario runs
   both agents on a scripted provider that says an hour.
2. **The account's state.** Claude Code's rate-limit event (`_claude/rateLimit`, already read by
   `host/crates/agent/src/usage/claude.rs`) carries `isUsingOverage`. True means the turn ran on usage credits,
   where the main conversation's TTL is five minutes
   ([Claude Code prompt caching](https://code.claude.com/docs/en/prompt-caching)). It moves the session to five
   minutes as soon as it arrives, before the turn's usage confirms it (unverified: that `isUsingOverage` lines up
   exactly with the five-minute TTL). No other agent's account state was found to say this.
3. **The agent's setting**, read from what Codync starts it with (its environment), where the agent lets the TTL be
   set and it doesn't depend on the model (Claude Code's, above). Codync sets none of them ([why](../../plans/idle-and-prompt-cache.md#decided)).
4. **Observed**: for agents that report cache reads, where nothing above applies (Amp, Droid, Mistral Vibe, Qoder,
   MiniMax, Cortex, Poolside, Devin). The gap is the pause before the turn (the last turn's end to this one's start);
   a session's first turn has none and teaches only what its usage says, and neither has the first after a compaction,
   whose own call read the cache in between. Only a turn's first model call shows whether
   the context was still cached, as each later one reads what the one before it wrote, and a turn's `usage` doesn't
   tell them apart. Nor do agents count alike: all the turn's calls (Claude Code, Codex, OpenCode, oh-my-pi, Amp,
   Gemini CLI, Mistral Vibe), its last call alone (Kilo), or the session so far (Copilot, Hermes), with the cached
   tokens beside the input or within it. So a turn counts only for what holds whichever way its agent counts:
   - its context was **still cached** when all it sent uncached is at most a quarter of what was there before the turn
     (or of what it sent, where the agent dropped some), in a chat with 50K or more in use. A bot's chats and threads
     send the same instructions and tools, and any of them keeps those cached for the others, so a smaller share, or a
     smaller chat, may only have found that;
   - it was **gone** when the turn read nothing, on the prefix the last turn sent, from an agent that has counted the
     cache before (some say zero without knowing). After a turn that told nothing of what it sent (stopped before its
     first answer, or failed) nobody knows when the model was last called, so the next one can't show it;
   - a turn that used a tool shows either only when its tokens are more than one call's, so that they surely take in
     the first one;
   - where the agent tells its calls apart (Copilot), the first call alone is read.

   Checked against every Codex turn after a pause in one computer's logs (56 of them, 2026-12-23), whose files have
   each call: of 52 caches still there 30 were seen, the rest nearly all in chats short of 50K, and none of the four
   that were gone was taken for kept, though each of those turns had still read the 10K every Codex chat there shares.
5. **What the provider states** for the agent, its sign-in and its model, from one file of facts with their sources
   and dates ([prompt caches](../../reference/prompt-caches.md)). An agent and model have a route there only where the
   agent's own docs or source make the provider certain (an `anthropic/claude-…` id on OpenCode, Kilo or Pi, Claude on
   CodeBuddy, a Kimi model with a key); any other session learns it from its turns.
6. **Bound**, where the provider documents a longest life (24 hours: OpenAI's extended retention, Gemini's implicit
   cache). Otherwise `cold_after` stays unknown: Cursor (which states 30 minutes at least for one model), Auggie, Kiro,
   Doubao and Grok report no cache figures and document no longest life, and DeepSeek's disk cache can last days. An unknown `cold_after` is never a guess: the rebase
   waits for evidence that the cache is gone (a turn that read nothing from it after a gap, which sets `cold_after` to
   that gap), so it never throws a warm cache away. Until then only a known `warm_for` brings the rebase. Their idle stop keeps today's fixed 30 minutes.

ACP's own `usage` has no field for how long a write is kept. The other agents that know it keep it to themselves:
OpenCode, oh-my-pi, Pi and Amp (their own output has it, their ACP side drops it), Hermes (its gateway tells its ACP
adapter until when a chat's cache is warm) and goose (only the time it asks for). Claude Code's guess from the sign-in
goes: its usage says.

Consumers:

- **Pings** refresh the cache without a turn, so while an agent pings (Hermes and Devin always, a bot with *Keep the
  cache warm* on) `last_call` is not the last read: `cold_after` stays unknown there unless the agent says when it
  last pinged.
- **The rebase's condition** reads both: about to expire = `now ≥ last_call + warm_for − 5 min`, cold = `now ≥
  last_call + cold_after`, so it never throws a warm cache away early. A time of the user's own reads neither.
  An agent with only a documented bound waits that long for one; one with an unknown `cold_after` waits for a cold
  read to set it.
- **Idle stop** (`lifecycle.rs` `idle_stop`) keeps its timers: 10 minutes where a reopened session reads the cache
  (`ResumeWarm`, Claude), since the cache, not the process, carries the next message. Elsewhere it reads the lower
  bound: `warm_for + 5 minutes` where `warm_for` is exact or learned, else today's fixed 30 minutes. A 24-hour bound
  never holds a process: that would keep an agent running a day for a cache the host can't see. An agent with an
  rebase ahead waits for it, and one already stopped is started for it ([the rule](design.md#the-rule)).
- The warm side reads `warm_for`, at most an hour (it must run before the cache could expire). **Rollover** reads `cold_after` (it
  starts over only once the cache is surely gone), falling back to today's five minutes where nothing is known, as
  now. Both move from the per-bot `cache.life.<bot>` to the per-session record, and the old key goes (no legacy key
  kept).
- **Turn usage log** (**built**: `turn usage` in `host.log`) adds `life_min` (the session's `warm_for` after the
  turn, in minutes) and `source`, in the bot's own chat.
