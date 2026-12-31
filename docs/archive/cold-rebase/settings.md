---
description: Read when you ask how Compact while idle and Keep the cache warm were decided, agent by agent.
---
# The two settings, as decided

As decided on 2026-12-19, with the time and size added on 2026-12-22. How it works now: [context and memory](../../features/context-and-memory.md#idle-time-and-chat-size) and [what agents do by themselves](../../features/context-and-memory/agents-own-settings.md).

Both sit next to *Summarize long chats* in the chat's model panel, on every client (iOS, Android, desktop, terminal
UI), and are kept per bot (its threads follow the bot, as with `compaction`).

## Contents

- [Compact while idle](#compact-while-idle)
- [Keep the cache warm](#keep-the-cache-warm)

## Compact while idle

- Bot field `idleCompaction` (bool, default `true`, labelled recommended): Codync rebases the bot's idle chat on the
  [condition](design.md#the-rule). It no longer depends on the threshold: under Auto the agent still compacts on its own at its
  limit, and the rebase also runs when the context is past the idle size or a warm patch other than memory waits. Off: no idle rebase (the user's manual
  compaction and the threshold's still rebase), and the agent doesn't wait past its idle stop for one.
- **Its time and size** (`idleCompactionAfter` in minutes, `idleCompactionSize` in tokens; `null`: recommended) are the
  user's to choose, below the switch. The recommended ones are worked out from what the provider says of its cache
  ([prompt caches](../../reference/prompt-caches.md)), whatever *Summarize long chats* says. How they work with the rest:
  [idle time and chat size](../../features/context-and-memory.md#idle-time-and-chat-size).
- **The compaction is always the agent's official one.** The rebase runs the agent's own compact command, so the row
  says what runs, truthfully: "On · Codync runs <agent>'s own /compact" (the command the agent lists), or "On · a new
  session with a summary" where the agent has none, or "Off". The bot carries it as `idleCompactionVia`: the command,
  or null for a new session.
- **The agents' self-triggered idle compaction stays off in Codync's launch.** It can't swap in the new prompt or
  servers, and it would compact a session Codync is about to rebase. Of the four agents that have one, Claude Code's
  never runs under Codync's `-p` stream-json anyway: its idle timer and its summary on resume need an attended
  session (interactive, or one of its own front ends), and Codync's launch is the SDK's `sdk-cli`, read from the
  2.1.337 binary; Codync also turns it off in its session settings. oh-my-pi's runs in its TUI only. OpenCode's
  experimental `idle_compaction` (up to 2.6.6; gone since) would run in ACP, so Codync keeps it off for its process.
  Hermes' runs for ACP sessions too, once its keep-alives end and the context is at least half its own threshold, and
  has no setting (1.0.8 source, `_cache_edge_watcher`): Codync takes its report between turns, so the chat isn't
  compacted twice ([a compaction at rest](../../features/context-and-memory.md#a-compaction-at-rest)).
- **The user's own config comes first**: a value the user set for the agent's own (Claude Code's `idleCompaction`,
  oh-my-pi's `compaction.idleEnabled`, OpenCode's `experimental.idle_compaction`) is the switch's value, shown
  read-only with `idleCompactionFrom: "agent"` ("From your agent's settings"). On there, Codync runs the rebase the
  user asked for, through the agent's own command, while the agent's self-triggered one stays off.
- Not idle compaction, so left alone: CodeBuddy's compaction before the next message after an hour idle (with half its
  window in use), and Hermes' `idle_compact_after_seconds` in ACP. Both run only when a message arrives and need the context still large, which
  the rebase has already made small.
- Analytics: `bot_updated` lists `idleCompaction` in `fields` and adds `idleCompaction` (its new value, as
  `slowNearLimit` does), and so for the time and the size (the number, or `recommended`); the rebase itself is the `rebase` event ([analytics](phases.md#analytics)).

## Keep the cache warm

- Bot field `cacheWarming` (bool, default `false`, labelled "recommended off"). Shown only for agents that send their
  own keep-warm pings (`codync_agent::warming::of(backend)`: pi, oh-my-pi, Hermes, Devin, Factory Droid; OpenCode's
  are off unless set, so it is listed too).
- Off: Codync starts the agent with its pings off for that process only (an environment variable, a flag or a config
  layer Codync owns: per agent in `codync-agent`, never by editing the user's own files). On: the pings on, through
  the same route where they are off by default (OpenCode). Per agent (read from source for pi 1.10.0, oh-my-pi 19.8.4, Hermes 1.0.6 and OpenCode 2.6.4; from the
  docs and the strings of the published binaries for Droid 1.38.0 and Devin 3000.17.20, which were never run):

| Agent | Its setting (default) | Where the user sets it | Off for one process | Source |
|---|---|---|---|---|
| pi | `cacheWarming` `off`/`streaming`/`idle` (`idle`) | `settings.json` in `PI_CODING_AGENT_DIR` or `~/.pi/agent`, global only | Codync's own extension answers `cache_warming_decision` with `stop` while the session is idle | `settings-defaults.ts`, `cache-warmer.ts`, docs/extensions.md |
| oh-my-pi | `providers.cacheWarming` (`idle`) and `providers.anthropic.cacheKeepalive` (`true`, a `cache_touch` every 30 s on Claude subscriptions) | `~/.omp/agent/config.yml` (profile, `PI_CODING_AGENT_DIR`), `<cwd>/.omp/config.yml` | an overlay file Codync owns through `PI_CONFIG_FILES`, setting both off | `settings.ts`, `config-overlays.ts`, docs/settings.md |
| Factory Droid | `anthropicConversationCacheMode` `5m`/`1h`/`5m-1h-keepalive` (default undocumented) | `~/.factory/settings(.local).json`, `<project>/.factory/` | none yet: the default is undocumented, and forcing `5m` would cut an hour's cache to five minutes if it is `1h`. Read-only, showing the user's own value, until a cloud CI scenario shows the default; only then does Off pass `--settings` with the non-keepalive value | docs.factory.com settings, release notes v0.70.0 |
| OpenCode | `warming` (off) | `opencode.json(c)`, user and project, or `settings.cache.warming` of a provider or a model | nothing to do (off by default); On sets `warming: true` through `OPENCODE_CONFIG_CONTENT` | `config/warming.ts`, `plugin/warming.ts` |
| Hermes | none: keep-alives always on for ACP sessions | only `prompt_caching.cache_ttl: off`, which turns caching off altogether | none | developer guide, `prompt_cache_lifecycle/edge.py` |
| Devin | none documented: the policy comes from Devin's server | none | none documented (an undocumented `DEVIN_CACHE_KEEPALIVE_MAX_PINGS` in the binary is not used) | changelog v3000.6.14 |

  Off by default holds wherever Codync can turn them off. Hermes and Devin can't be (a reading of the decision, not
  part of it), so they show the switch on and read-only, "<agent> keeps its own pings and has no setting to turn them
  off", with a row each in [upstream agent bugs](../../upstream-agents/README.md). Each Off route is checked by a cloud
  CI scenario before it ships; one that fails there moves its agent to the read-only rows.
- **The user's own config comes first**: when the agent's own settings set the pings (on or off), or a cache TTL, or
  an idle behavior, Codync doesn't override it. The bot's JSON carries `cacheWarmingFrom: "agent"` with the value it
  read. The apps show the switch read-only with "From your <agent> settings", as they show the agent's own compaction
  size beside Auto.
- Analytics: `bot_updated` lists `cacheWarming` in `fields` and adds `cacheWarming` (its new value); a new
  `cache_warming_applied` at each agent start for an agent that has pings: `agent`, `state` (`off`/`on`, `unknown`:
  Droid without the user's own value), `from` (`bot`: the switch, `agent`: the user's own config, or an agent that
  keeps its own).
