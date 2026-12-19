# Warm patch and cold rebase

**Status: proposed** (2026-12-19). The maintainer named both terms on 2026-12-19. They asked for every scenario where
they apply, every agent Codync runs, and the cache's time to live (TTL) read live per turn instead of guessed.
[Decisions](#decisions-for-the-maintainer) lists the questions this plan needs answered before it is built.

## Words

| Term | Meaning |
|---|---|
| **warm patch** | While a session's prompt cache is warm, a change to what Codync put in its context (instructions, memory index, profile, computers, connectors, settings) reaches the agent only as a note appended at the start of its next turn. A note is one `<warm_patch kind="…">` element built by `host/src/prompt`. The system prompt and tool list stay byte for byte as the cache holds them. |
| **cold rebase** | Once that cache has expired and nothing of the bot's runs, the host rebuilds what was fixed at session start (the instructions and the MCP server set) from the current state before the next turn. The warm patches since are folded in, and the session's ledgers are reset to the new opening. A cold cache is written again in full anyway, so the rebuild costs nothing extra. |
| **cache expiry** | When the provider drops the cached prefix: the session's last model call plus the TTL of what that call wrote ([live TTL](#live-ttl)). A hit refreshes the TTL on every provider that documents one, so the last call counts, not the first. |

Both terms go into the shared names table ([file structure](../architecture/file-structure.md#names)).

## Sources this plan relies on

- [Idle stop and the prompt cache](idle-and-prompt-cache.md): `CacheLife` (`host/crates/memory/src/compaction.rs`),
  `Actor::known_cache_life` (`host/src/agent/bot/compaction.rs`), the idle stop (`host/src/agent/bot/lifecycle.rs`),
  the background-work hold (`host/src/agent/bot/background_work.rs`).
- [Context and memory](../features/context-and-memory.md): the per-session snapshot (`context.<bot>.<session>`,
  `host/src/chat/context.rs`: `resolve`, `invalidate`, `mark_applied`, `mark_told`, `mark_announced`), the memory
  ledger (`chat::memory::opened`/`reopened`), `<memory_update>`, `<agent_profile_update>` and `context::Missing`.
- [Prompt format](../architecture/prompt-format.md) and `host/src/prompt/` (`tag.rs`, `attrs.rs`, `note.rs`).
- [Conversation runtime](../architecture/conversation-runtime.md): bots, threads and work; holds on an agent.
- `host/src/agent/bot/session.rs` (`ensure_session`, `Actor::mcp_servers`, `add_project_servers`),
  `host/src/agent/bot/queue.rs` (`Cmd::Update`: what sets `restart_before_turn`), `lifecycle.rs` (`restart_stale`,
  `keeper_restarted`), `host/src/api/marketplace.rs` and `host/src/market/requests.rs` (`Cmd::RefreshTools`).
- `host/crates/agent`: `acp/capabilities.rs` (`Adapter::resume_reads_cache`, `sessions.system_prompt`), the native
  adapters ([native adapters](../architecture/native-adapters.md); `native/claude/launch.rs`,
  `native/claude/session.rs` `usage`, `native/codex/session.rs` `thread_params`, `turn_usage`), and
  `host/crates/agent/src/usage/claude.rs` (the rate-limit event).
- [Usage limits](../features/usage-limits.md) and the [upstream agent pages](../upstream-agents/README.md).
- [Remote computers](remote-computers-and-groups.md#a8-keeping-the-two-computers-apart): its `<computers>` update is
  this plan's first warm patch (`kind="computers"`), agreed with that thread.

## What holds today

Codync already keeps much of a session append-only:

- **Instructions are frozen per session.** `context::resolve` renders a session's instructions once and stores them.
  Profile changes go out as `<agent_profile_update>`, memory changes as `<memory_update>`, the shared-memory switch as
  one line, and paragraphs a frozen prompt predates as `codync_note kind="instructions"`. Claude gets the same frozen
  prompt back when its stopped agent reopens the session, and the measured cache reads show it holds
  ([measured](idle-and-prompt-cache.md#measured-does-a-reopened-session-read-the-cache)).
- **The tool list is not frozen.** Every reopen sends `mcp_servers()` as it is now. Many settings set
  `restart_before_turn`, so the agent stops and reopens its session with a new server set before its next turn,
  warm cache or not ([scenarios](#every-scenario)).
- **Nothing ever folds the patches back in.** A session that lives for weeks (a chat, with compactions) carries every
  patch since it opened. Only a new session gets a fresh opening: *New session*, a rollover, a model, folder or agent
  change.
- **The TTL is guessed.** `known_cache_life` is learned from turns 6–55 minutes apart (`CacheLife::observed`), or for
  Claude guessed from the sign-in (subscription: an hour, API key: five minutes). It is kept per bot, not per session.
  It misses an account that moves onto usage credits mid-day (five minutes from then on), and it knows only two
  values.

One finding from this research: Claude Code keeps the system prompt it recorded on a session's first request, also
after `--resume`. A new `--append-system-prompt` takes effect only after a compaction or in a new conversation
([prompt caching: resuming a session](https://code.claude.com/docs/en/prompt-caching)). So the re-render
`context::invalidate` asks for (after the move from the old memory) never reached a resumed Claude session.
`mark_applied` still recorded it as applied and reset `announced`, so a profile change that session hadn't heard was
dropped. The build fixes this as part of the Claude route ([per agent](#every-agent)).

## The rule

At the start of every turn, for the session the turn uses (`ensure_session`):

1. **Warm, or anything of the bot's still runs**: no rebuild. Every change since the session's opening that it hasn't
   heard goes in front of the message as `<warm_patch>` elements, one per kind. The prompt and tool list stay as the
   session opened with them.
2. **Cold and at rest**: cold rebase, by the agent's route ([per agent](#every-agent)), when something changed since
   the opening (a fresh render differs from the snapshot, or the server set differs from the one the session opened
   with). With nothing changed there is nothing to rebuild, so the turn goes on as today.

**Cold** means the [cache expiry](#live-ttl) has passed: now ≥ the session's last model call + its TTL. An unknown
TTL is never cold: no rebase on a guess. A cache already lost another way also counts as cold: a model switch, fast
mode on or off, an agent upgrade, a compaction the agent just ran (the system part is still cached there: see
[decision 3](#decisions-for-the-maintainer)).

**At rest** is the existing hold set, nothing new:

- the bot's `at_rest()` minus the turn being started: no other turn running, nothing queued ahead of it, no open
  approval or question, no group or workflow turn active, no cancel pending;
- no detached background work in its agent (`background_work`, `runs_in_background`, the check
  `restart_when_free` already does);
- none of the bot's threads working (`work` tasks in `working` or `needsYou`): the maintainer's rule. Their sessions
  are their own; a rebuilt chat would describe them anew while they still report into the old picture.
- no adopted agent waiting to be replaced while it holds work (`restart_when_free`).

A rollover due (`rollover_due`, a large conversation gone cold) goes first: its new session is rendered fresh, so a
rebase would only repeat it.

What a rebase resets, per session (`context::rebase`, a per-session form of `invalidate`):

- the snapshot: `system` re-rendered, `system_identity` and `announced` set to the identity now, `told` emptied (the
  new opening has every paragraph), `applied` cleared until the agent confirms the new prompt;
- the memory ledger: opened and heard both at the current revision (`memory::opened`), and the shared-memory switch
  recorded as heard;
- the server set it opened with (a new `context.servers.<bot>.<session>` fingerprint: names and arguments, never
  tokens);
- the computers it was told of (the remote thread's state, by the same ledger shape).

## Every scenario

Everything that today changes a session's instructions, tool list or MCP servers, forces a new session, or is
carried as an appended note. *Prefix* names what the change touches in the cached request: the system prompt
(**system**), the tool definitions (**tools**), or only later messages (**messages**).

| # | Scenario | What changes | Prefix | Today | New |
|---|---|---|---|---|---|
| 1 | Memory files change (the bot's, shared, dreaming, an edit on the computer) | the `bot_memory` index and `MEMORY.md` the opening holds | messages | `<memory_update>` line on the next message | warm patch `memory` (same line); cold rebase renders the opening at the current revision |
| 2 | Shared memory turned on or off for the bot | the memory section | messages | one line, `memory::shared_switched` | warm patch `memory_switch`; folded in |
| 3 | Name, description, skills, projects, project settings line | `agent_profile`, `bot_skills` | messages | `<agent_profile_update>`, only the changed parts | warm patch `profile`; folded in |
| 4 | Lead role given or taken | the profile, and the `chat` server's `--lead` tools (`open_plan`) | messages; tools stale | profile update only; the tool stays as the session opened with it | warm patch `profile`; cold rebase opens the `chat` server with the current `--lead` |
| 5 | A host update adds or changes a paragraph of the instructions (`context::Missing`, `PRECEDENCE`) | `codync_instructions` | messages | told once (`codync_note kind="instructions"`), `PRECEDENCE` with every message | warm patch `instructions`; folded in |
| 6 | Instructions re-rendered after the memory move (`context::invalidate`) | the whole prompt | system | re-rendered on the next turn, warm or not; a resumed Claude ignores it and its profile updates are lost (above) | becomes a pending rebase: applied only cold |
| 7 | A connector turned on or off for the bot | MCP set | tools (deferred on Claude Code: none) | agent restarts before its next turn, reopening with the new set | off: now, a safety boundary (the tools go); on: [decision 1](#decisions-for-the-maintainer) |
| 8 | A connector the bot asked for is set up (`request_connection` completes) | MCP set | tools | restart before the next turn, "Continue your work" note | as 7 "on", [decision 1](#decisions-for-the-maintainer) |
| 9 | A connector the bot has is edited (credentials) | its proxy process; tools usually the same | none, when the tools are the same | restart before its next turn | unchanged: the restart keeps prompt and tools, so it is cache-safe |
| 10 | A connector paused or back (`market::unavailable`) | MCP set | tools | left out of new sessions; back through `RefreshTools` | warm patch `connectors` ("paused", "back"); folded in at the rebase |
| 11 | Computer use turned on or off (`cfg.computer`) | the computer MCP server | tools | restart before the next turn | as 7 |
| 12 | Remote computers turned on or off (plan A) | the `<computers>` block; the `remote` server's tools are stable | messages | being built as an update note | warm patch `computers`; the `<computers>` block rendered anew at the rebase |
| 13 | Team management turned on or off (`manage_team`) | the `manage` server | tools | restart | as 7 |
| 14 | Codync's memory turned on or off | the `memory` server (always loaded) and the memory section | tools, system | restart | off: now (the user withdraws it); on: as 7 "on" |
| 15 | The harness's own memory kept or not (`own_memory::kept`) | what the agent reads at start (its own memory prompt) | system (the agent's) | restart; resumes, or a new session if it can't | waits for a cold rebase (warm patch `settings`); a new session where it can't resume stays as today |
| 16 | Claude Code's session messaging (`agent_messaging`) | the agent's settings | none known | restart | waits for a cold rebase; settles once measured ([per agent](#every-agent)) |
| 17 | The project's agent settings linked or not (`.mcp.json`, links) | MCP set, links | tools | restart | as 7 |
| 18 | The size the agent compacts at (`agent_compact_at`) | the agent's settings | none | restart | waits for a cold rebase |
| 19 | Turbo crossed, the sandbox, folder trust | the process's permission boundary | none | restart | unchanged: safety, applied now |
| 20 | Sign-in replaced, a cloud computer's keeper restarted | the process's credentials | none | restart (`restart_stale`, `keeper_restarted`) | unchanged: prompt and tools stay, so it is cache-safe |
| 21 | Model, folder, agent or another login | a new session (or a model switch, which has its own cache) | all | restart with a recap | unchanged: a new session is a fresh render. The cache is cold by definition, so a switch inside the session counts as cold for the rule |
| 22 | Fast mode, effort (where they keep separate caches) | the live session | cache lost | set on the live session | unchanged; the next turn counts as cold for the rule |
| 23 | An agent dropped Codync's servers (OpenCode, `ServersLost`) | MCP set | tools | restart, reopening with them | unchanged: a repair |
| 24 | A compaction | the conversation layer | messages | patches sent again after it | unchanged; [decision 3](#decisions-for-the-maintainer) |
| 25 | Rollover (a large conversation gone cold, or long away) | a new session from a handoff | all | handoff card | unchanged, and it goes before a rebase |
| 26 | *New session*, `/new` | a new session | all | fresh render | unchanged |
| 27 | A thread's or group chat's session, a workflow step's | each has its own snapshot | as above | as above | the same rule per session, with its own TTL clock ([live TTL](#live-ttl)) |

The safety rows (7 off, 14 off, 19, 20) stay immediate: "guide, don't fence" exempts permission and isolation
boundaries ([overview](../architecture/overview.md#guide-agents-dont-fence-them)). A tool the user took away goes at
once, even at the price of a cache write.

## Warm patch

- One new tag, `warm_patch` (`Tag::WarmPatch`), with `kind` from a new `PatchKind` enum in `host/src/prompt/attrs.rs`:
  `memory`, `memory_switch`, `profile`, `instructions`, `computers`, `connectors`, `settings`. It replaces
  `memory_update` and `agent_profile_update`, and the `codync_note kind="instructions"` resend. The words inside stay
  as they are, so what an agent reads changes only in the tag around it. Trust is unchanged: heading and role are
  ours, names and descriptions are data.
- Each kind keeps the ledger it has today (`announced`, `told`, the memory ledger, the switch ledger). Computers and
  connectors get one of the same shape: what the session opened with, and what it has heard since. A patch is said
  once, once its turn went through, and again after a compaction, as today.
- `turn_finished` keeps `context_bytes` and `reminders`, and adds `patches` (how many warm patches the turn carried).

## Cold rebase, per route

Each agent gets one route (`Adapter::rebase_route`, in `codync-agent`, beside `resume_reads_cache`), picked from what
its upstream supports. Each route is proven by a `tools/agent-upstream` scenario, `cold-rebase`, before it is turned
on ([verification](#verification)).

| Route | How | Who |
|---|---|---|
| `reopen` | The reopen (`session/load` or `session/resume`) carries the new `systemPrompt` and `mcpServers`, and the agent uses them. | agents that rebuild their prompt per process or per request ([per agent](#every-agent)) |
| `fork` | `session/fork` of the session in a new process with the new instructions and servers. The fork is a new conversation with the full history, so the agent records the new prompt. The bot moves to the fork's id, and the old session is closed. | agents that keep a recorded prompt on resume but record a fresh one for a fork (to prove: Claude Code) |
| `compact` | The agent's own compaction runs at the cold point, then the first message carries the fresh `<bot_profile>` marked as replacing, as after any compaction today. | first-message agents with a compaction command ([decision 2](#decisions-for-the-maintainer)) |
| `fresh` | A new session, seeded with the conversation so far (`agent::fallback::carry`, as after a move to another agent), and the old one closed. | agents with neither ([decision 2](#decisions-for-the-maintainer)) |
| none | Append-only always, with a row on the agent's upstream page saying why. | only where none of the above works |

The MCP set rebuilds with any route that starts a process: each reopen already sends `mcp_servers()`.

## Every agent

_Filled from the per-agent research below._

## Live TTL

The rule, the idle stop, idle compaction and rollover all key off one per-session record, kept in `kv` as
`cache.<bot>.<session>`:

- `life`: `CacheLife`, which grows to `FiveMinutes`, `ThirtyMinutes`, `OneHour`, `OneDay` (best effort: Gemini
  implicit, DeepSeek, OpenAI 24 h retention), `Unknown`;
- `source`: `usage` (the turn's own usage says what it wrote), `limits` (the account's state says), `default` (the
  provider's documented default for the model), `observed` (`CacheLife::observed`, as today), `guess`;
- `last_call`: the end of the session's last model call (its last turn's end), which a hit or write refreshes.

`expiry = last_call + life`. Per session, not per bot, since a thread, a group chat and the chat each have their own
prefix. Each signal, best first:

1. **The turn's own usage.** Claude Code's `result.usage.cache_creation` splits what a turn wrote by TTL
   (`ephemeral_5m_input_tokens`, `ephemeral_1h_input_tokens`): seen in Codync's own fixture
   (`host/crates/agent/src/native/fixtures/claude-2.1.337-tool-permission.jsonl`), and also per model in
   `modelUsage` (`cacheCreationEphemeral5mInputTokens`, `…1hInputTokens`). Codync's adapter drops them today
   (`native/claude/session.rs` `usage`). It will pass them on as ACP `usage._meta.cacheWrites`
   (`{"5m": n, "1h": n}`). The host reads `OneHour` when the hour bucket is above zero, else `FiveMinutes` when the
   five-minute bucket is. Subagents, compaction and titles write five-minute entries, so the hour bucket decides
   (unverified: whether `result.usage` sums subagent calls; `modelUsage` per model settles it either way).
   Other agents: per [every agent](#every-agent).
2. **The account's state.** Claude Code's rate-limit event (`_claude/rateLimit`, already read by
   `host/crates/agent/src/usage/claude.rs`) carries `isUsingOverage`. True means the turn ran on usage credits,
   where the main conversation's TTL is five minutes
   ([Claude Code prompt caching](https://code.claude.com/docs/en/prompt-caching)). It moves `life` to `FiveMinutes`
   as soon as it arrives, before the turn's usage confirms it (unverified: that `isUsingOverage` lines up exactly
   with the five-minute TTL). Codex: no signal found yet.
3. **The provider's default for the model**: OpenAI GPT-5.6+ at least 30 minutes, earlier models best effort
   (Codex sends no TTL, [idle and prompt cache](idle-and-prompt-cache.md#provider-cache-lifetimes)), and the table
   per agent.
4. **Observed** (today's rule) and **guess** (Claude from its sign-in), only where none of the above exists.

Consumers:

- **Cold rebase**: cold = `now ≥ expiry`, with a known `life`.
- **Idle stop** (`lifecycle.rs` `idle_stop`): `CacheLife` → `cache life + 5 minutes` becomes
  `expiry + 5 minutes`, per session.
- **Idle compaction and rollover** (`codync_mem::compaction`): read the same record instead of the per-bot
  `cache.life.<bot>`, which goes (no legacy key kept).
- **Turn usage log** (`turn usage` in `host.log`) adds `life` and `source`.

## Analytics

- `warm_patch`: `agent`, `kind`. Sent once per patch that went out.
- `cold_rebase`: `agent`, `route` (`reopen`/`fork`/`compact`/`fresh`), `reasons` (the kinds folded in, plus `servers`),
  `outcome` (`done`/`failed`/`skipped`), and with `skipped` `held` (`turn`/`queue`/`background`/`threads`/`adopted`).
- `turn_finished` adds `cache` (`read`: most of the input read from cache, `cold`: written in full, `none`: no cache
  figures), `cache_life`, `cache_life_source`, `patches`, and `rebased: true` on the first turn after a rebase. A
  rebased turn should be `cold`. A `read` one means it was rebased while the cache was still warm, which is the bug
  to watch.
- A *Bug fixes* insight for the Claude re-render that was marked applied but ignored ([fixing a bug](../features/analytics.md#fixing-a-bug)):
  `cold_rebase` `route: fork` on Claude with `outcome`, per app version.

## Verification

- Unit tests (`host/src/agent/bot/`, `host/src/chat/context.rs`, `host/crates/memory`):
  - a change while warm only appends (the prompt and server set sent on the reopen are the stored ones, and the
    message carries the `warm_patch`);
  - a cold bot at rest rebuilds (new prompt, ledgers reset, no patch on the message);
  - each hold blocks the rebuild: a running thread, detached background work, a queued turn, an unknown TTL;
  - the safety rows still restart at once;
  - the live TTL: the hour bucket, the five-minute bucket, overage, the fallbacks in order.
- Fake agents (`host/tests/fixtures/`): a scripted ACP agent with `systemPrompt`, one with first-message
  instructions, and the Claude fake with `cache_creation`, through a host test that waits out a shortened TTL
  (`CODYNC_IDLE_STOP_SECS`, extended to the TTL for tests).
- Cloud CI (`tools/agent-upstream`, never an agent installed on this computer): a `cold-rebase` scenario for every
  agent. One turn, a profile change, the cache made cold (a test-only knob that sets the session's `expiry` to now),
  a second turn. The scripted model checks that the request's system text (or first message) holds the new
  description and no `warm_patch`. A `warm-patch` scenario does the same without the cold knob and checks the
  opposite. Agents that fail it get a `known` entry naming their upstream row.
- Measurement after release: `turn_finished` `cache` on rebased turns, per agent.
- e2e: the desktop Playwright and iOS Maestro flows that change a profile, memory and a connector, walked against
  the sandbox host (minimal e2e), since what the apps show doesn't change.

## Phases

One build, all of it, once the decisions are answered:

1. Live TTL: the Claude adapter's `cacheWrites`, the overage signal, `CacheLife`'s new values, the per-session
   record, its consumers (idle stop, compaction, rollover), analytics.
2. Warm patch: `Tag::WarmPatch` and `PatchKind`, the existing notes moved onto it, ledgers for computers and
   connectors (with the remote thread's state).
3. Cold rebase: the rule in `ensure_session`, `context::rebase`, the routes, `Adapter::rebase_route`, the Claude fix
   above.
4. The scenarios' new behaviors (the table), `restart_before_turn` split into *now* (safety, repair) and *at the
   rebase*.
5. The `cold-rebase` and `warm-patch` agent-upstream scenarios, upstream rows for any agent left append-only.
6. Docs: [context and memory](../features/context-and-memory.md), [conversation runtime](../architecture/conversation-runtime.md),
   [prompt format](../architecture/prompt-format.md), [idle and prompt cache](idle-and-prompt-cache.md) (TTL moved
   here), [analytics events](../reference/analytics-events.md), the upstream pages; a patch version bump, with
   `codync-agent` and `codync-mem` raised.

No client changes: nothing the apps show changes, and nothing crosses the wire (no `minApp`).

## Decisions for the maintainer

1. **A tool given while the cache is warm** (a connector or computer use turned on, team management, Codync's
   memory, the project's `.mcp.json`, a connection the bot itself asked for). On Claude Code with tool search, a
   server added later comes as a deferred tool and keeps the cache, so it can apply now at no cost. On agents that
   load tools upfront, adding one rewrites the tool list:
   - **A. Now everywhere** (today): the agent restarts with the new server before its next turn and pays one cache
     write on agents that load tools upfront.
   - **B. Wait for the cold rebase**: a warm patch says the tool is on and arrives at the next cold rebase (up to the
     TTL, an hour on a Claude subscription). A connection the bot asked for waits too.
   - **C. Now where it's free, else wait, except what this conversation asked for** (recommended): Claude Code (and
     any agent shown to defer tools) restarts now. Elsewhere a warm patch waits for the rebase. A connection the bot
     requested, or a tool the user turned on in reply to the bot, applies now anyway, since the user is waiting on
     it.
2. **Agents that can't take a new prompt on a reopen or a fork** (first-message agents):
   - **A. `compact` route** (recommended where the agent has a compaction command): at a cold point with patches
     pending, the agent's own compaction runs, then the fresh profile goes in. Lossy like any compaction, but the
     next message would have paid the whole context anyway.
   - **B. Ride along only**: no compaction just to rebase. The patches fold in at the next compaction, rollover or
     new session.
   - **C. `fresh` route**: a new session seeded with the conversation so far.
3. **A compaction as a rebase point**: right after a compaction the conversation layer is rewritten, but the system
   prompt and tools are still cached. Should the first turn after a compaction also rebuild the instructions (a few
   thousand tokens written again) when patches are pending? Recommended: no, unless the cache is cold by its TTL.
