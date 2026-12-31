---
description: Read before you change Compact while idle or Keep the cache warm for one agent, or when an agent compacts or pings by itself while its bot is idle.
---
# What agents do by themselves while a bot is idle

Some agents summarize an idle session on their own, and some keep its prompt cache warm with requests of their own. Codync's two switches, *Compact while idle* and *Keep the cache warm* ([context and memory](../context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction)), decide both, by the same two rules:

- **The user's own agent config comes first.** A value set there is the switch's value, shown read-only as coming from the agent's settings (`idleCompactionFrom`, `cacheWarmingFrom`: `agent`). Codync reads it at each start.
- **The user's files are never changed.** What Codync sets holds for the process it starts.

## Idle compaction of their own

It stays off in Codync's launch, also where the user turned it on: it can't take the current instructions and servers, and would compact a session Codync is about to [rebase](../../architecture/agent-prompt-and-cache.md#6-the-rebase). The user's *on* then has Codync compact, through the agent's own command (`codync_agent::idle_compaction`, `agent::idle_compaction`).

| Agent | Its setting (default) | Under Codync |
|---|---|---|
| Claude Code | `idleCompaction` in any settings file (on) | Off in the session settings. It wouldn't run anyway: its timer needs an attended session (read from the 2.1.337 binary) |
| oh-my-pi | `compaction.idleEnabled` (on) | Its ACP sessions run no idle work, so nothing is set |
| OpenCode | `experimental.idle_compaction` or `OPENCODE_FLAGS` (off; gone since 2.6.7) | Taken out of `OPENCODE_FLAGS`, and off in `OPENCODE_CONFIG_CONTENT` |
| Hermes Agent | none | Can't be kept off (1.0.8 source). It is [heard](../context-and-memory.md#a-compaction-at-rest) instead, so the chat isn't compacted twice |

Left alone, as both run only when a message arrives and need a large context: CodeBuddy's compaction after an hour idle, and Hermes' `compression.idle_compact_after_seconds`.

## Keep-warm pings

Requests an agent sends only to keep the provider's cache from expiring. They spend the user's usage for a chat that may never go on, so they are off unless the user turns them on (`codync_agent::warming`, `agent::warming`; [what they cost](../../architecture/agent-prompt-and-cache.md#8-idle-compaction-is-the-rebase)). The switch shows only for these agents, and a change restarts the agent before its next turn.

| Agent | Its setting (default) | Where the user sets it | Codync's switch |
|---|---|---|---|
| pi | `cacheWarming`: `off`, `streaming`, `idle` (`idle`) | `settings.json` in `PI_CODING_AGENT_DIR` or `~/.pi/agent` | Off: Codync's pi extension stops them |
| oh-my-pi | `providers.cacheWarming` (`idle`), `providers.anthropic.cacheKeepalive` (on) | `config.yml` in `~/.omp/agent` or the project's `.omp`, or an overlay of the user's | Off: an overlay file of Codync's (`PI_CONFIG_FILES`), after the user's own |
| OpenCode | `warming` (off), also for one provider or model | `opencode.json(c)` | On: `warming` through `OPENCODE_CONFIG_CONTENT` |
| Factory Droid | `anthropicConversationCacheMode`: `5m`, `1h`, `5m-1h-keepalive` (undocumented) | `settings.json` or `settings.local.json` in `~/.factory` or the project's `.factory` | Only shown. Forcing `5m` could cut an hour's cache to five minutes |
| Hermes Agent, Devin | none: always on | nowhere | Only shown, as on |

- The routes are read from each agent's source and unit-tested. No run against the agents has checked them.
- PostHog `cache_warming_applied` at each start of an agent that pings: `agent`, `state` (`on`, `off`, `unknown` for Droid without a value of the user's) and `from`.
- With pings on, the chat's [cache time](cache-lifetime.md) has no upper bound until its turns show one.
