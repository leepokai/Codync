---
description: Read when you ask what each phase of the warm patch and the rebase built, how it was checked and what was left out.
---
# What each phase built

All built in pull requests into `dev` on 2026-12-20.

1. **Built: the two settings** ([settings](settings.md)): `idleCompaction` and `cacheWarming` on the bot, freed from the
   threshold, each agent's pings turned off per process and the user's own config read (`codync-agent`), the switches
   on iOS, Android, desktop and the terminal UI next to *Summarize long chats*, the website's pictures of that panel,
   the user manual, analytics. What stands is on [context and memory](../../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction).
   Since phase 5 the switch turns the idle rebase on or off. Not built with it: the cloud CI
   scenarios that check each agent's Off route (`tools/agent-upstream` has none), so pi's and oh-my-pi's Off and
   OpenCode's On are read from their source, not seen in a run; OpenCode's `idle_compaction` running in ACP is
   unverified by a run as well.
2. **Built: live TTL** (#1331): Claude's adapter passes `cache_creation` on (`cacheWrites`), and Codex's keeps
   `cacheWriteInputTokens`. The overage signal, the per-session record with its two bounds and its sources per
   agent. Its consumers: idle stop, idle compaction, rollover. Analytics. `codync-mem` raised.
3. **Built: what the switch says**: the *Compact while idle* row says what runs: "On · Codync runs <agent>'s own
   /compact" (or "a new session with a summary"), "Off", and "From your agent's settings" where the user's own config
   decides ([settings](settings.md#compact-while-idle)), on every client and the website, from the bot's `idleCompactionVia`;
   the agents' self-triggered idle compaction kept off in Codync's launch even where the user turned it on (their
   value is the switch's, run through the agent's own command). What stands is on [context and memory](../../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction).
4. **Built: warm patch**: `Tag::WarmPatch` and `PatchKind`, the existing notes moved onto it (`<memory_update>`,
   `<agent_profile_update>` and the `codync_note kind="instructions"` resend are gone; the words inside are the
   same, and each note kept its place before or after the message), ledgers for computers and connectors
   (`market::told`: what the session opened with, what it heard since), a warm reopen sending the server set the
   session opened with (`agent::bot::opened_servers`, `context.servers.<bot>.<session>`), and decision 1 for
   connectors in `Cmd::Reconfigure` and `Cmd::RefreshTools` (`agent::bot::tools_change`: turned off or asked for,
   now; turned on or back, now on an agent that defers its tools or once the cache is cold, else a warm patch).
   Analytics: `warm_patch`, `turn_finished` `patches`. A project server's own command and arguments after `--` are
   read from its `.mcp.json` on a warm reopen (recording them could keep its secrets). Its stepping stone (every
   compaction restarting into a session whose server set changed, `servers_after_compaction`) is gone with phase 5: the rebase
   folds a changed server set in, and holds while the agent runs work in the background, which a stop would end.
5. **Built: rebase** (`host/src/agent/bot/rebase.rs`): the one sequence (compact in the session as it opened, as a
   hidden turn with dreaming first; stop the agent, always, unless it runs work detached, which the user's or the
   threshold's compaction then leaves running, its changes going on as warm patches; a stopped compaction is no
   rebase; its next start takes the current launch settings and
   reopens the session, `session/resume` first (`Capabilities::reopen`, Antigravity's registry build included); the
   snapshot rendered anew by `context::rebase` and the memory, connectors, computers, opened-servers and TTL records
   reset to it; or, with no compact command, a new session seeded with Codync's recap, `Change::Rebase`). Every
   Codync-triggered compaction runs it: the user's `/compact`, the threshold's (run only if still due), and the
   condition's (`codync_mem::compaction::Idle`, `Actor::check_rebase`), checked on the idle tick, a turn's end,
   a background job's end, a thread's report (before its turn), a warm patch added (`Cmd::Reconfigure`, `Cmd::RefreshTools`), a wake
   (a gap of over a minute between the actor's ticks) and a message, whose turn waits behind it in the queue. One
   tried or found held isn't tried again until a new input (`Conversation::rebase_tried`, `rebase_held`). A due
   rollover goes first; a stopped agent is started for it. The agent's own compaction keeps today's behaviour
   (`context_compacted`). `restart_before_turn` split by `tools_change::Apply` (`Now`, `AtRebase`): now for another
   login, Turbo, keep-warm pings, a tool taken away or asked for, a tool given on a deferring agent or a cold cache;
   at the rebase for a tool given to an upfront agent while warm (computer use, team management, a project link and
   Codync's memory too, as 7), and for the settings the agent reads as it starts (Claude Code's session messaging,
   the size it compacts at, its own memory where it resumes), the `settings` reason; a change waits only where a rebase can come (`Actor::can_rebase`: the bot's own chat, *Compact while idle* on, a cache that ends within the hour, `codync_mem::compaction::Idle::folds_changes`, i.e. a `warm_for` of 30 minutes or more or a `cold_after` of an hour at most, and an agent that can reopen its session or has no compact command); anywhere else it applies now, as before this plan, and a warm reopen there sends the current servers, but a tool given to a thread or group chat, whose session is [append-only](../../architecture/prompt-format.md#append-only), waits until its cache is gone (`Actor::tools_wait`). Analytics: `rebase` and
   `turn_finished` `rebased`. Decided while building: Codex stays on the first-message route (moving live sessions
   onto `developerInstructions` would change where their instructions live mid-conversation; the replacing
   `<bot_profile>` carries the latest after each rebase); an agent that can't reopen a session keeps its process
   after the compaction and isn't rebased by the condition; Codync's carry replaces the `long` handoff card for an
   agent with no command. The `warm-patch` and `rebase` scenarios in `tools/agent-upstream` run in CI only, never
   on the maintainer's computers; the upstream rows for Cline's and Cortex's MCP gaps are on their pages.

Docs move with each: [context and memory](../../features/context-and-memory.md), [conversation runtime](../../architecture/conversation-runtime.md),
[prompt format](../../architecture/prompt-format.md), [idle and prompt cache](../../plans/idle-and-prompt-cache.md), [analytics
events](../../reference/analytics-events.md), the upstream pages. The bot's new fields are additive, so no `minApp`.

## Contents

- [Analytics](#analytics)
- [Verification](#verification)

## Analytics

- `warm_patch`: `agent`, `kind`. Sent once per patch that went out.
- `rebase`: `agent`, `cache` (`warm`: before expiry, `cold`: after it), `cause` (`manual` (the
  user's `/compact`), `threshold` (*Summarize long chats* at a turn's end), or what made the condition hold:
  `idle_tick`, `turn_end`, `background_end`, `thread_end`, `patch`, `wake`, `message`, `next_turn`), `via` (`compact`: the agent's own command, `fresh`: a new session with
  a summary, `in_place`: beside its work), `reasons` (the patch kinds folded in, plus `size` when the context was past the idle-compaction size),
  `outcome` (`done`/`failed`/`skipped`), with `skipped` `held`
  (`turn`/`queue`/`compacting`/`background`/`threads`/`adopted`), and for one its size made due whose time and size it
  ran by (`time`, `idle_minutes`, `size`).
  It takes the place of `context_compacted` for every compaction Codync triggers; `context_compacted` stays for the
  agent's own, mid-turn or (`idle`) between turns.
- `turn_finished` adds `cache` (`read`: most of the input read from cache, `cold`: written in full, `none`: no cache
  figures), `patches`, and `rebased` (`warm`/`cold`: the cache the rebase ran on) on the first turn after a rebase. The first turn after a rebase
  writes the new prefix in full; `cache: cold` rebases per agent show how often the moment before expiry was missed.

## Verification

- Unit tests (`host/src/agent/bot/`, `host/src/chat/context.rs`, `host/crates/memory`):
  - a change while warm only appends (the prompt and server set sent on the reopen are the stored ones, and the
    message carries the `warm_patch`);
  - the condition holds at `warm_for` minus five minutes, or past `cold_after`, with a non-memory patch or a large
    context, and not with memory alone, the switch off, the bot not at rest, or an unknown TTL;
  - each input re-checks it: a turn, background work or a thread ending, a patch added, a wake, a message (which
    waits for the rebase);
  - the rebase restarts with the current servers and instructions, runs the agent's compact command (or a fresh
    session where it has none), and resets the ledgers;
  - each hold blocks it: a running thread, detached background work, a queued turn;
  - the safety rows still restart at once.
- Fake agents (`host/tests/fixtures/`): a scripted ACP agent that lists `/compact`, one that lists none, and the
  Claude fake, through a host test with a shortened TTL.
- Cloud CI (`tools/agent-upstream`, never an agent installed on this computer), every agent in `accepted.json` plus the
  ones the catalog offers that it doesn't run yet (Qoder, MiniMax, Poolside, Cortex and the others with no entry, added
  in the same change):
  - `warm-patch`: one turn, a profile change, a second turn with the cache still warm. The scripted model (aimock)
    sees the same system text and tools as the first request, and a `warm_patch` in the message.
  - `rebase`: the same, then the rebase. The model is asked for the summary (the agent's compact command) or sees a
    new session seeded with one, and the next turn carries the new description (in Claude's system text, else in the
    fresh `<bot_profile>`) and the new server set's tools, and no `warm_patch`.
  - `cache-time`: the scripted model says it wrote for an hour, and the agents that pass that on (Claude Code,
    Copilot) have the chat go by it. It keeps no cache of its own (aimock), so what a turn reads after a pause is
    checked on recorded usage in the host's tests.
  - An agent that fails gets a `known` entry naming its upstream row and stays on warm patches until the row is gone.
- Measurement after release: `rebase` by `cache`, `cause` and `outcome`, and `turn_finished` `cache` per agent.
- e2e: the desktop Playwright and iOS Maestro flows that change a profile, memory and a connector, walked against
  the sandbox host (minimal e2e), and the *Compact while idle* row's new detail.
