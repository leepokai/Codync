# Learning from dsh-context

Status: **built** (2026-12-20), except currency estimates. It records what
[dsh-context](https://github.com/bowenliang123/dsh-context) does, what Codync already covers, and which
mechanisms are worth taking. The maintainer chose to build the whole list below, with the
decisions in [Open questions](#open-questions).

Sources, read on 2026-12-20 from a local checkout of dsh-context `0.97.0` at `512e4833`
(2026-12-20): [README_en.md](https://github.com/bowenliang123/dsh-context/blob/main/README_en.md),
[docs/host-client-principles.md](https://github.com/bowenliang123/dsh-context/blob/main/docs/host-client-principles.md),
[docs/model-pricing-mapping.md](https://github.com/bowenliang123/dsh-context/blob/main/docs/model-pricing-mapping.md),
[docs/compatibility.md](https://github.com/bowenliang123/dsh-context/blob/main/docs/compatibility.md),
and the matching Codync pages named below. The plugin was not installed or run: DeepSeek Harness
is a coding agent, and [agents on this computer](../guides/test-stack.md#agents-on-this-computer)
asks before a new one is started. UI claims below are from the plugin's own README and source.

Codync is a personal agent remote: named bots on the user's computer, messaged from the phone
([roadmap](../roadmap.md)). dsh-context is a DeepSeek Harness plugin that sits *inside* that
harness and reads its session log. The useful borrowings are the questions it answers for a
person watching a long session, rebuilt from what Codync already sees over ACP. A copy of the
plugin, a DeepSeek-only dashboard, and a reconstruction of the assembled model request stay out.

## What dsh-context is

dsh-context (`dsh-context` on npm, Apache-2.0) is "context insight and management" for DeepSeek
Harness. Five surfaces tell one story: what the agent is carrying, how it got there, and what it
did with it.

| Surface | What it answers |
|---|---|
| **Context Insights** | Every session at a glance: billed tokens, estimated cost, cache-hit rate, a 7-day chart, an 8-week heatmap, skill / tool / command tallies, and a card per session |
| **Context tab** (and right-sidebar panel) | One session: stats, composition of the window, a per-request timeline, a browser of what that request held, events that changed the window, file activity, command executions |
| **Fleet tab** | The agent family: Agent Network (current agent, parent, subagents), Cross-Agent Collaboration swimlanes, Teamwork Tasks (with `blocked-by` chains) and Event Inspection |
| **`/context`** | The same composition and browser, without leaving the chat |
| **Preferences** | Panel entry, default range, timeline defaults, and a system-prompt prefix / suffix joined around every session |

The host half folds the harness session log into projections (`contextTimeline`,
`contextHeaders`, `contextActivity`). The client half draws them. Occupancy and composition
read the same official token-meter projections as the chat composer's context ring
(`contextPressure` / `contextBreakdown`), so the card and the ring never disagree. Category
figures are the harness's own chars/4 heuristic; a pinned step also shows the provider's
actual prompt, output and cache. Cost is a models.dev list-price estimate, documented as a
reference, never an invoice.

The plugin's own rules ([host-client principles](https://github.com/bowenliang123/dsh-context/blob/main/docs/host-client-principles.md)):
the host owns the numbers; the client loads on demand, pages, and keeps a sliding window;
slim summaries stay in the projection cache, and the bulky per-event detail is folded again
from the durable log when a card opens; caches have a key, a TTL and a capacity; cold reads are
serialized (foreground before background) and skipped when the V8 heap is past two thirds.

## The constraint: Codync sits outside the agent

dsh-context can open the assembled request because it runs inside DeepSeek Harness: system
prompt sections, tool schemas, injected skills, the surface of messages, and the official
token meter. Codync talks to every agent over ACP
([agent prompt and cache](../architecture/agent-prompt-and-cache.md#3-acp-as-codync-uses-it)).
The harness owns the conversation. Codync never replays the transcript into a session
([context and memory](../features/context-and-memory.md)).

What Codync already sees, and what it does not:

| Fact | Where Codync has it | What the apps show |
|---|---|---|
| How full the window is (`usage_update` `used` / `size`) | Actor memory for every session (`compaction.rs` `track_usage`). Written live per whole-percent change for side rows (`is_side_id`, which covers threads and group chats: `work::context_use`, kv `thread.context.<thread>`); saved at turn end for the bot's own chat in kv `compaction.<bot>.<session>` (`Conversation { used, size, ... }`, reset to `used: 0` on compaction until the next reading) | A thread's Usage sheet: `88% full`, `176k of 200k tokens` ([a thread's header](../features/work.md#a-threads-header); `work/tasks.rs` and `work/archive.rs` carry it on work rows, not group chats). The bot's own chat puts none of it on the wire (`hub/sync.rs` sends only `compaction`, `compactionTokens`, `agentCompactSize`). A thread whose plan ring is hidden shows context nowhere on the phones or the desktop |
| Prompt-cache read / write / uncached input of a turn | `session/prompt`'s `usage` on Claude Code and Codex through Codync's native adapters (`cachedReadTokens`, `cachedWriteTokens`, `inputTokens`, `outputTokens`, where `inputTokens` is uncached input). Other ACP agents: only what that agent puts on the answer | `turn usage` in `host.log` (both main chat and threads). In the bot's own chat, `turn_finished` carries the live cache TTL (`cache_ttl_source`, `cache_warm_minutes`, `cache_cold_minutes`), never the token counts. [Idle stop](idle-and-prompt-cache.md) already asked for a field saying whether the first turn after a reopen read the cache |
| Compaction | `compaction_update`, or a drop in context use by more than half | Notices and `context_compacted`; no timeline of why the window changed |
| Tool calls, thinking, plans | Transcript `entries` (`kind` `tool` / `thought` / `plan`); a tool's output is kept up to 6 000 bytes (`acp::truncate`, `tool_entry.rs`), its `input` trimmed to 400-char strings / 6 000 JSON bytes with secrets redacted (`tool_input.rs`) | The working pill's steps, Full conversation, a thread's transcript |
| Files the agent touched | `data["toolKind"]` (`read`, `edit`, …), `locations` and `diffs` on `tool` entries | The step itself. The Library holds what was *shared*, not what was read or edited |
| Shell commands | `toolKind == "execute"` entries; `Entry` carries `created_at` and `updated_at`, not dedicated start/end execution timestamps | The step itself |
| Subagents (Claude Code) | `parent` and `subagent` (`kind`, `model`, `tokens`, `toolUses`, `durationMs`) on tool entries | Indented under the launching call ([chat messages](../features/chat-messages.md#while-it-works)) |
| What Codync itself put in the session | Frozen instruction snapshot (`context.<bot>.<session>`), `<memory_update>`, `<agent_profile_update>`, `<codync_note>`, `<warm_patch kind="computers">` (other warm patches planned in [cold rebase](cold-rebase.md)), MCP servers handed at `session/new` | Invisible as a composition. `turn_finished.context_bytes` is the size of what the host added around the message, never the text |
| The assembled request (system prompt, tool schemas, the history the model actually saw) | Not on ACP | Nowhere. Reconstructing it from Codync's transcript would disagree with the harness after a compaction, a prune, or a tool the agent loaded later |

A DeepSeek Harness bot in Codync is still an ACP client of `dsh --profile acp`
([DeepSeek Harness](../upstream-agents/deepseek-harness.md)). dsh-context's projections live
in the harness web UI, not on that ACP profile, so a Codync bot on DeepSeek Harness gets the
same facts as any other ACP agent.

## What Codync already covers

- **Plan limits**, not tokens: Usage screens, the thread ring, widgets, the menu bar
  ([usage limits](../features/usage-limits.md)). A reading never starts a model turn.
- **Window occupancy of a thread**, as one percent and a token pair.
- **Compaction and rollover**, driven by that occupancy and the live cache TTL
  ([context and memory](../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction),
  [warm patch and rebase](cold-rebase.md)).
- **The transcript as the record of work**: tools, diffs, commands, subagents, the Library
  ([artifacts](../features/artifacts.md)).
- **Threads and collaboration as the family**: a bot's event box, task `after` dependencies,
  `tell_thread`, `message_bot` conversations, and each task's thread with its own session
  ([work](../features/work.md)). Claude Code subagents stay inside one session.

dsh-context's Insights page, Context browser and Fleet tab have no counterpart. The gap is
visibility of tokens, cache and composition, not a missing control loop.

## What is worth taking

Each item is a mechanism Codync can build from facts it already has, or from a small additive
host record. None of them needs the assembled request.

### 1. Keep each turn's usage, and show the cache

The host already reads `answer["usage"]` in `after_turn` to log `turn usage` (for both main
chat and threads) and to learn the main chat's cache TTL (`compaction.rs`, `cache_ttl.rs`).
The counts themselves are dropped when the turn ends.

Worth keeping, per turn, never the prompt text: `inputTokens`, `cachedReadTokens`,
`cachedWriteTokens`, `outputTokens`, and Claude's `cacheWrites` by TTL when present. From
those: billed input, cache-hit rate (`cachedRead / (cachedRead + cachedWrite + input)`), and
whether this turn was warm or cold. That denominator assumes `inputTokens` is uncached input,
as Codync's Claude and Codex native adapters report (`claude/session.rs`, `codex/session.rs`);
any other ACP adapter that includes cached reads inside `inputTokens` must be normalized in
`codync-agent` (`agent facts in the crate, bot policy in the host`) before computing a rate.

Where it shows:

- A thread's Usage sheet, under Context: last turn's cache, and the session's hit rate.
- The bot's own chat, which today shows no occupancy and no cache at all (item 2).
- `turn_finished`: `cache` (`read` / `cold` / `none`) as [cold rebase](cold-rebase.md#analytics)
  already proposes, plus the first turn after a reopen, which
  [idle stop](idle-and-prompt-cache.md#recommendation) still lists as proposed. Counts stay
  off PostHog if a later rule wants them; the category is enough to see a Claude Code release
  that broke resume.

An ACP agent that sends no `usage` on `session/prompt` reports `none`. The host does not
invent a hit rate from occupancy.

This is the highest-value piece. Cache warmth is what the idle stop, the rebase and the
user's tokens actually depend on, and today only `host.log` shows it.

### 2. Surface the bot's own chat occupancy

The host already saves `{used, size}` for the bot's main session at turn end in
`compaction.<bot>.<session>`, and `work::context_use` already writes `{used, size}` live per
whole-percent change for threads. What is missing is putting the bot's main-chat occupancy on
the wire and updating it mid-turn with the same whole-percent throttle.

Worth exposing `{used, size}` for the bot's active session (`bots.session_id` already names
whichever session is active, including on a fallback, and `Hub::bot_json` already receives
`row.session_id`), clearing it on *New session*, and reading it in O(1) on the emit path
(`hub/sync.rs` runs under `Hub::emit_lock`, so no scan). The Summarize long chats setting
already appears once the agent reports a window (`note_agent_window`); the occupancy that
setting is about should be visible too.

A thread whose plan ring is hidden currently shows context nowhere on the phones or the
desktop. Occupancy does not depend on a plan reading: a Context line can stand without the
ring.

### 3. A zero-turn Context view (sheet or non-colliding command)

What makes dsh-context's `/context` useful is answering "what is this session carrying right
now?" without spending a model turn. Codync can answer with the facts it owns, for both the
bot's own chat and a thread:

- occupancy and window, when the agent has reported them;
- last turn's cache figures, when the agent sent them;
- the live TTL (`warmFor` / `coldAfter` / source), where tracked (currently main chat only);
- last compaction, and the Summarize long chats threshold;
- the size of the frozen instruction snapshot (`context.<bot>.<session>`) and of the last
  host-added notices / warm patches, as bytes Codync added, marked as Codync's own share and
  not the window — plus whether the frozen snapshot has pending changes waiting for a rebase
  (the one part of dsh-context's prompt diff that Codync actually owns).

**Do not blindly shadow `/context`:** Claude Code lists its own `/context` in
`available_commands_update` (which *can* inspect Claude Code's real internal prompt, tools and
memory). Adding `context` to `BUILT_IN` (`host/src/agent/bot/commands.rs`) would hide the
agent's own `/context` on Claude bots. Opening Codync's summary as a Context / Usage sheet
(available in every chat and thread, without a slash collision) avoids that conflict while
keeping Claude Code's `/context` reachable when the user wants the harness's own breakdown.

That is dsh-context's `/context` reduced to facts Codync owns. It is not a browser of the
assembled request. A view that claimed to list "system prompt / tools / messages" from
Codync's transcript would be a different, and false, feature.

### 4. A short log of why the window changed

dsh-context's Context Events card lists injection, compaction, prune, model switch, with the
producer and the token delta. Codync already has the session lifecycle events that matter for
its own design: compaction, rollover / *New session*, a model or agent change, a fallback, and
`<warm_patch kind="computers">` (with the remaining warm patches and the rebase joining once
[cold rebase](cold-rebase.md) lands). Today they are scattered across notices, analytics and
`host.log`, not in one list a person can open.

Worth a per-session event list, capped, built by the host from those facts: kind, time,
occupancy before and after when both readings exist, and the cache of the turn that followed.
No reconstruction of harness-internal injections Codync never saw.

This is the view that makes compactions, rebases and cold resumes readable without opening
`host.log`.

### 5. Occupancy over the session, from the readings already streamed

`usage_update` arrives through a turn. The host keeps only the last reading. A slim series of
`(time, used, size)` per session, one point per whole-percent change (the same throttle
`context_use` already uses), is enough for a sparkline: growth, the drop at compaction, a
session that never reports a window.

dsh-context draws one stacked bar per *model request*, split by category. Codync does not
see requests or categories. A line of occupancy is the honest chart. Per-request bars wait
on an agent that reports them.

### 6. File activity and command executions, folded from the transcript

The transcript already holds every tool call the agent reported. dsh-context's File Activity
and Command Executions cards are folds of that same kind of log: one row per path (read /
written / searched), line deltas from edits, one row per command with status and duration.

Worth a host fold over a chat's or a thread's `tool` entries, loaded when the card opens
(dsh-context's own rule: slim head in the live state, detail on demand). Paths and command
lines stay on the computer; analytics get counts only. The Library stays what was shared.

Limits to keep in the UI: a tool output is truncated at 6 000 bytes (`acp::truncate`) and
arguments are trimmed (`tool_input.rs`), some agents omit `toolKind` or `locations`, and a
command the agent ran inside another tool may not appear. `Entry` also stores only `created_at`
and `updated_at`, not dedicated command start/end times (`updated_at - created_at` is 0 ms
when an agent sends an already-completed call, and drifts if a later update touches the row);
showing reliable durations requires recording a completion timestamp or duration on the entry.
The card should say when a row is incomplete.

### 7. A family view of one bot

dsh-context's Fleet tab combines a subagent tree, cross-agent collaboration swimlanes, team
tasks and an event stream. Codync's family is the bot plus its threads (with their `after`
dependencies, `tell_thread` messages and `message_bot` conversations), and, inside a session,
Claude Code's subagents already shown under their launch.

Worth a live list, not a new graph language: the bot's chat occupancy, each working thread's
occupancy and plan ring, and each finished subagent's tokens where the launch recorded them.
The Threads list already has the rows; this adds occupancy and token totals on that family,
so a person can see which session is filling the window.

### 8. Cross-session totals, once turns keep their usage

dsh-context's Insights page (today / 7 days / 30 days, cache-hit rate, a heatmap) needs a
ledger of turns. Once item 1 stores usage, the host can fold a daily ledger per computer
(and per bot), capped (dsh-context keeps 400 days), and the Usage area can show tokens and
cache beside plan limits.

Cost in currency is a poor fit: most Codync bots run on a subscription, and
[usage limits](../features/usage-limits.md) already forbids calling a provider API with an
agent's login. A list-price estimate, labelled as a reference, is optional and later. Plan
windows stay the number that stops work.

### 9. Host-owned numbers, slim live state, detail on demand

Independent of any new screen, dsh-context's host-client principles match Codync's
[host owns the logic](../architecture/overview.md#host-owns-the-logic):

- Fold and aggregate on the host; clients draw. Heavy folds over SQLite or transcripts run
  through `spawn_blocking` (the Rust host equivalent of dsh-context's `foldWorker`), never on
  the async runtime or under `Hub::emit_lock`
  ([host execution](../architecture/overview.md#host-execution)).
- Keep a slim head on the wire (occupancy, last turn, TTL); load a timeline, a file list or
  a command list when the card opens.
- Cap every retained series; drop the oldest day, event or point.
- Clean up per-bot and per-thread records in `Store::delete_bot` (alongside `compaction.*`,
  `cache.*` and `thread.context.*`), and respect `threadKeepDays` when old threads are pruned.

These apply to any of the items above. They are not a reason to add a dashboard first.

## What not to take

| dsh-context | Why it stays out |
|---|---|
| Context browser of the assembled request, DNA mode, tool-schema source chips | ACP does not expose the request. A rebuild from Codync's transcript would drift from the harness |
| Official `contextPressure` / `contextBreakdown` | DeepSeek Harness projections, not on the ACP profile Codync starts |
| System-prompt prefix / suffix on every session | Codync freezes instructions per session so the prompt cache stays warm. A live prefix would rewrite the front of the request ([agent prompt and cache](../architecture/agent-prompt-and-cache.md#1-how-a-turn-reaches-the-model)) |
| models.dev cost as a headline KPI | Subscriptions; no provider billing API with the agent's login |
| DeepSeek account / API balance | One vendor; Codync already reads plan limits per agent |
| Plugin recommendations and sponsor pills | Not a Codync surface |
| Installing dsh-context into a Codync bot | The plugin needs the harness web client; Codync drives `dsh` over ACP |
| chars/4 composition of Codync's transcript as "the window" | Occupancy from `usage_update` is the agent's own figure. A second, estimated composition would disagree with it |

## Suggested order

The maintainer chose to build the whole list. The order that reuses the most and unblocks
the rest:

1. Persist turn usage and surface the bot's own chat occupancy on the wire (items 1 and 2).
   Additive wire fields; every client that shows a thread's Context shows the bot's too.
2. The zero-turn Context view and the cache line on Usage (items 3 and 1). No new chart yet.
3. The session event list and the occupancy sparkline (items 4 and 5).
4. File and command folds, then the family list (items 6 and 7).
5. Cross-session totals (item 8), only after the ledger exists.

A UI change lands on iOS, Android, desktop and the terminal UI together
([cross-platform UI](../../AGENTS.md)), and updates any pictured screens in `web/` and the
matching page in `web/content/docs/` ([user docs](../guides/user-docs.md)). New wire fields
stay additive so older apps and hosts keep working without raising `minApp` or `minHost`
([compatibility](../reference/compatibility.md)). Each new feature adds its PostHog events in
the same change: opened, range picked, and a failure category, never a path, a command or
prompt text ([analytics](../features/analytics.md#adding-a-feature)).

## Open questions

Decided on 2026-12-20:

1. Cache figures stay shown only where the adapter's shape is known (Claude Code and Codex
   through Codync's adapters). Other ACP agents report `none` until a later measurement.
2. The bot's own chat occupancy appears in the chat header and on the Context / Usage sheet,
   and rides `Hub::bot_json` on the wire.
3. The zero-turn Context view is a UI sheet, plus the slash command `/codync-context`.
   Claude Code's own `/context` stays reachable.
4. Currency estimates stay out of this change. A list-price estimate, labelled as a
   reference, remains optional later. Tokens, cache and plan windows are what this change
   shows.
5. The turn-usage ledger is kept for 400 days, as dsh-context does.
