# Warm patch and cold rebase

**Status: decided, being built** (2026-12-19). The maintainer named both terms on 2026-12-19. They asked for every
scenario where they apply, every agent Codync runs, and the cache's time to live (TTL) read live per turn instead of
guessed, and decided the [four questions](#decisions) the plan raised.

## Words

| Term | Meaning |
|---|---|
| **warm patch** | While a session's prompt cache is warm, a change to what Codync put in its context (instructions, memory index, profile, computers, connectors, settings) reaches the agent only as a note appended at the start of its next turn. A note is one `<warm_patch kind="…">` element built by `host/src/prompt`. The system prompt and tool list stay byte for byte as the cache holds them. |
| **cold rebase** | Once that cache has expired and nothing of the bot's runs, the host rebuilds what was fixed at session start (the instructions and the MCP server set) from the current state before the next turn. The warm patches since are folded in, and the session's ledgers are reset to the new opening. A cold cache is written again in full anyway, so the rebuild costs nothing extra. |
| **cache expiry** | When the provider drops the cached prefix: the session's last model call plus the TTL of what that call wrote ([live TTL](#live-ttl)). A hit refreshes the TTL on every provider that documents one, so the last call counts, not the first. |

Both terms go into the shared names table ([file structure](../architecture/file-structure.md#names)).

## Sources this plan relies on

- [Idle stop and the prompt cache](idle-and-prompt-cache.md): `CacheTtl` (`host/crates/memory/src/cache_ttl.rs`, which
  replaced `CacheLife`), `Actor::cache_ttl` (`host/src/agent/bot/cache_ttl.rs`), the idle stop (`host/src/agent/bot/lifecycle.rs`),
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
  this plan's first warm patch (`kind="computers"`), proposed to that thread on 2026-12-19 and named so in its plan
  (branch `codync/a`).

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
([prompt caching: resuming a session](https://code.claude.com/docs/en/prompt-caching)). By those docs, the re-render
`context::invalidate` asks for (after the move from the old memory) wouldn't reach a resumed Claude session, while
`mark_applied` records it as applied and resets `announced`, dropping a profile change that session hadn't heard.
Unverified: before 2.1.265 any system-prompt flag turned the recording off, so older Claude Code builds did take the
new prompt. The `warm-patch` scenario settles it ([verification](#verification)), and the build fixes `mark_applied`
with the Claude route if it holds.

## The rule

At the start of every turn, for the session the turn uses (`ensure_session`):

1. **Warm, or anything of the bot's still runs**: no rebuild. Every change since the session's opening that it hasn't
   heard goes in front of the message as `<warm_patch>` elements, one per kind. The prompt and tool list stay as the
   session opened with them.
2. **Cold and at rest**: cold rebase, by the agent's route ([per agent](#every-agent)), when something changed since
   the opening (a fresh render differs from the snapshot, or the server set differs from the one the session opened
   with). With nothing changed there is nothing to rebuild, so the turn goes on as today. A lossless route
   (`reopen`, `servers`) runs for any change. A lossy one (`compact`, `fresh`) runs only for a change the conversation
   can't simply be told: the server set, computers, the instructions, the profile. Memory alone never triggers one,
   since a memory patch is a line pointing at the files and the bot already reads memory when it matters. Most cold
   returns change only memory, so lossy rebases stay rare: the measurement is `cold_rebase` per route, per bot, per
   day.

A warm reopen (the agent stopped by its idle stop while the cache still holds, which Claude does after 10 minutes)
sends the server set the session opened with, not the current one: names, commands and arguments as recorded, with
ports and tokens filled in fresh. Today it sends `mcp_servers()` as it is now, so any drift (a connector, `.mcp.json`
edited on disk, a renamed clash) lands on the first warm reopen and costs a cache write on agents that load tools
upfront.

**Cold** means the [cache expiry](#live-ttl) has passed: now ≥ the session's last model call + its TTL. A TTL known
only as a bound (an agent that reports no cache figures) is cold once its upper bound has passed. A cache already lost
another way also counts as cold: a model switch, fast mode on or off, an agent upgrade. A compaction the agent just ran
does not: the system part is still cached there ([decision 3](#decisions)).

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
| 7 | A connector turned on or off for the bot | MCP set | tools (deferred on Claude Code: none) | agent restarts before its next turn, reopening with the new set | off: now, a safety boundary (the tools go); on: [decision 1](#decisions) |
| 8 | A connector the bot asked for is set up (`request_connection` completes) | MCP set | tools | restart before the next turn, "Continue your work" note | as 7 "on", [decision 1](#decisions) |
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
| 24 | A compaction | the conversation layer | messages | patches sent again after it | unchanged; [decision 3](#decisions) |
| 25 | Rollover (a large conversation gone cold, or long away) | a new session from a handoff | all | handoff card | unchanged, and it goes before a rebase |
| 26 | *New session*, `/new` | a new session | all | fresh render | unchanged |
| 27 | A thread's or group chat's session, a workflow step's | each has its own snapshot | as above | as above | the same rule per session, with its own TTL clock ([live TTL](#live-ttl)) |
| 28 | A host update changes Codync's own MCP tool descriptions or server instructions | tools | tools | the next process start loads them; on a warm reopen (after the idle stop) a cache write on agents that load tools upfront | unavoidable, since the old host's servers are gone: a host update counts as a cold point for the rule, and the rebase folds whatever else waits |
| 29 | The project's `.mcp.json` edited on disk | MCP set | tools | read again on every reopen (`project_settings::session_servers`) | warm reopen keeps the recorded set (above); warm patch `connectors`; folded in |
| 30 | A server renamed to avoid a clash with the agent's own config (`mcp_names::avoid_clashes`) | MCP names | tools | renamed again on every reopen | warm reopen keeps the recorded names; folded in |
| 31 | Composio turned on or off | the `composio` server | tools | in the set on the next start | as 7 |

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

A cold rebase rebuilds two things, which each agent may take by a different path:

- **The MCP server set**: almost every agent takes `mcpServers` on a reopen in a new process (ACP: "Agents SHOULD
  connect to all MCP servers specified" on `session/load`,
  [session setup](https://agentclientprotocol.com/protocol/v1/draft/session-setup.md)). Several only add or replace
  servers inside a process they already run (OpenCode, Kilo, goose, Qwen and Kimi for a session they hold), so the
  rebase always restarts the agent process. The restart costs seconds, and the cache is cold anyway.
- **Codync's instructions**: where they live decides the path. With a system-level channel (Claude's
  `--append-system-prompt`, ACP `systemPrompt`), the channel is refilled. With the first message (`<bot_profile>`, most
  agents today), the profile sits in the recorded history, and reopening can't replace it whatever the agent rebuilds
  of its own prompt. So the rebase either moves Codync's instructions to a system-level channel the agent offers, or
  resets the history.

Each agent gets one route (`Adapter::rebase_route` in `codync-agent`, beside `resume_reads_cache`), the best its
upstream offers. A route is turned on only after the agent's `cold-rebase` scenario passes in cloud CI
([verification](#verification)).

| Route | How | Cost |
|---|---|---|
| `reopen` | Restart, then reopen with the new instructions on the agent's system-level channel and the new `mcpServers`. The agent applies them on the reopen. | none beyond the cold write |
| `compact` | Restart and reopen with the new servers, then the agent's own compaction, after which it re-reads its system-level instructions (Claude Code: "Claude Code switches to the current prompt"; Codex: `thread/compact/start` installs the full initial context with the new `developerInstructions`). A first-message agent gets the fresh `<bot_profile>` marked as replacing on the next message, as after any compaction today. | the summary replaces the history: lossy, [decision 2](#decisions) |
| `fresh` | Restart, `session/new` with the new instructions and servers, seeded with the conversation so far (`agent::fallback::carry`, as after a move to another agent); the old session closes. | as `compact`, with Codync's carry instead of the agent's summary |
| `servers` | Only the server set is rebuilt (restart and reopen). Used when the only patches pending are the server set's (connectors, computers, settings that only touch servers): the history keeps the profile, which hasn't changed. | none |
| none | Append-only always, with a row on the agent's upstream page saying why. | |

Three agents rebuild part of this themselves:

- oh-my-pi holds prompt and tool changes as "head drift" while its cache is warm, and replaces the head once it is cold
  (`session/agent-session.ts:3405`).
- pi and DeepSeek Harness (on `deepseek-flash`) append a changed system section after the cached history.

Those are their own prompt sections. Codync's profile still needs one of the routes above.

## Every agent

Researched 2026-12-19 from each agent's official docs, its source at the default branch where it is public, and
else its published package or binary read as text (strings of a binary, a minified bundle: the weakest source, so
marked as such in the row). No agent was installed or run on this computer; *unverified* marks what no source states. *Channel* is where Codync's instructions can live at
system level. Today every agent but Claude Code gets them in the first message: none advertises ACP `systemPrompt`
(`Instructions` in `host/src/agent/bot/mod.rs`). *MCP* is whether a reopen in a new process takes a new
`mcpServers`. *Tools* is upfront (a change rewrites the tool list) or deferred (tool search: a server added later
keeps the cache). *TTL* is how the host learns it ([live TTL](#live-ttl)).

| Agent | Reopen / fork | Channel for Codync's instructions | MCP | Tools | Route | TTL | Own idle compaction | Sources |
|---|---|---|---|---|---|---|---|---|
| Claude Code | `--resume` / `--fork-session` | `--append-system-prompt`, but a resumed session keeps the prompt recorded on its first request until a compaction; `--system-prompt-snapshot off` (2.1.257+) rebuilds it every request instead. Whether a fork records a fresh one: unverified | yes (`--mcp-config` each launch; servers added later come as deferred tools) | deferred; Codync's own `alwaysLoad` | `reopen` with `--system-prompt-snapshot off`, once the scenario shows the warm reopen still sends identical bytes; else `compact` (`/compact` switches to the current prompt) | **exact**: `result.usage.cache_creation.ephemeral_5m/1h_input_tokens` (main loop only; subagents in `modelUsage`); `isUsingOverage` in the rate-limit event | yes, `idleCompaction` (on; 200K+ tokens after about 54 min idle, `CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS`), in any settings file; interactive terminal, VS Code and the desktop app only, not `-p` or the SDK ([settings](https://code.claude.com/docs/en/settings-reference#idlecompaction), changelog 2.1.299). Codync turns it off in its session settings unless the user set it | [CLI reference](https://code.claude.com/docs/en/cli-reference), [prompt caching](https://code.claude.com/docs/en/prompt-caching), [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking); `native/claude/launch.rs`, `session.rs` |
| Codex | `thread/resume` / `thread/fork` | `developerInstructions` on `thread/resume` (Codync uses the first message today); a resumed thread sends only context diffs, so new ones reach the model after a compaction (read in source, unverified by a run). `baseInstructions` applies at once but replaces Codex's own base prompt | yes (`config` `mcp_servers.*`) | deferred (`tool_search`, models that support it) | `compact` (resume with new `developerInstructions` and servers, then `thread/compact/start`) | no TTL field; server default (≥30 min on GPT-5.6+, Codex sends no `prompt_cache_ttl`); usage has `cachedInputTokens` and `cacheWriteInputTokens` (Codync drops the write) | no (codex-rs: only a manual `/compact` test) | openai/codex `ThreadResumeParams.ts`, `core/src/session/mod.rs`, `client.rs`, `spec_plan.rs` |
| Cursor | `session/load` / none | none (first message); rules files re-read on load: unverified | sent; honoured on load unverified | unknown | `fresh` | unknown, and no usage events at all: bound | no (changelog) | [cursor](../upstream-agents/cursor.md); forum.cursor.com |
| GitHub Copilot | `session/load` / CLI `/fork` only | ACP `systemPrompt` unverified (its SDK's resume takes `systemMessage`) | yes ("provide MCP servers when starting or loading sessions") | deferred (`deferTools: auto`) | `reopen` if `initialize` advertises `systemPrompt`, else `compact` (`/compact` over ACP) | ACP usage cached read/write; SDK's `assistant.usage.cacheExpiresAt` (not on ACP): observed | no: "background compaction" starts at 80% of the window (`backgroundCompactionThreshold`), not when idle ([context management](https://docs.github.com/en/copilot/concepts/agents/copilot-cli/context-management)) | github/copilot-cli `changelog.md`; github/copilot-sdk docs |
| Gemini CLI | `session/load` / none | GEMINI.md and its own prompt are rebuilt on load; `GEMINI_SYSTEM_MD` replaces the whole prompt (untried) | yes, merged over settings | upfront | `fresh` (no ACP `/compress`) | Gemini implicit, best effort up to 24 h: bound | no (source) | gemini-cli `acpSessionManager.ts`, `core/src/core/client.ts`; [caching](https://ai.google.dev/gemini-api/docs/caching) |
| Google Antigravity | `session/resume` / CLI `/fork` only | unverified (closed source) | unverified | behind `call_mcp_tool` | `compact` if ACP `/compact` works, else `fresh` | unverified (Gemini implicit assumed): bound | no (`/compact` docs) | [antigravity](../upstream-agents/antigravity.md); antigravity.google CLI docs |
| Qwen Code | load, resume / fork | `--append-system-prompt` per process, rebuilt on load | yes (new process) | deferred | `reopen` (Codync's instructions move to the flag) | `cache_control` 5 min, 1 h with `cacheRetention`; read tokens only | no; `context.clearContextOnIdle` (60 min) clears old tool results on the next request, without a summary (`client.ts`) | qwen-code `acpAgent.ts`, `core/client.ts`, `dashscope.ts` |
| Kimi Code | load, resume / fork | none: the profile is rendered once and recorded | yes (new process; a fork ignores them) | deferred | `fresh` | Kimi API 5 min default; no cache fields over ACP | no (source) | MoonshotAI/kimi-code `server.ts`, `profileService.ts`; [context caching](https://platform.kimi.ai/docs/guide/context-caching) |
| Kilo | load, resume / fork | its `instructions` files, re-read every request (the list itself read at start) | in a new process (adds only inside one) | upfront | `compact` (`/compact`), or `reopen` through an instructions file Codync owns (to prove) | ephemeral 5 min; read and write reported | no (source: no `idle_compaction` flag in its OpenCode fork) | Kilo-Org/kilocode `acp/service.ts`, `session/prompt.ts`, `instruction.ts`, `transform.ts` |
| Cline | `session/load` / none | none; its own prompt is rebuilt on load | **no**: ACP `mcpServers` are ignored altogether, a gap today too ([cline](../upstream-agents/cline.md)) | upfront | `fresh` for the profile; MCP can't follow | 5 min on Anthropic routes; no usage over ACP: bound | no (source) | cline `apps/cli/src/acp/acpAgent.ts`, `session-updates.ts` |
| OpenCode | load, resume / fork | none for Codync's profile; its own instructions re-base at a compaction | in a new process (adds or replaces inside one) | deferred (Code Mode) | `compact` | 5 min unless the model sets `cache.ttl`; read and write reported | yes, experimental and off: flag `idle_compaction` (`experimental.idle_compaction`, `OPENCODE_FLAGS`), sessions of 200K+ tokens, swapped in on the next prompt only if the cache expired (`schema/config/flag.ts`, `core/session/compaction.ts`); runs in its core session, so in ACP too (unverified by a run). Codync leaves it off; where the user turns it on, Codync's own stays off | anomalyco/opencode `cli/src/acp/service.ts`, `sessions.ts`, `session/projector.ts`, `cache-policy.ts` |
| Pi | `session/load` (resume and fork on pi-acp `main`, unreleased) | none over ACP; Codync's own pi extension can set `systemPrompt` in `before_agent_start` | only at start (`CODYNC_PI_MCP_SERVERS`): restart | deferred | `reopen` through the extension (to prove), else `compact` | 5 min, 1 h with `PI_CACHE_RETENTION=long`; no cache fields over ACP: default | no: `cacheWarming` only (docs/settings.md) | pi-acp `src/acp/agent.ts`; earendil-works/pi `agent-session.ts`, `docs/settings.md` |
| oh-my-pi | load, resume / fork | none; holds its own head until cold | yes, replaces the whole set | deferred | `compact` (its own head re-bases itself) | short, 1 h on Anthropic OAuth; read and write reported | yes, `compaction.idleEnabled` (on, 200K tokens, 300 s), but only in its TUI: SDK, RPC and ACP sessions run no idle work (docs/compaction.md, docs/sdk.md) | can1357/oh-my-pi `acp-agent.ts`, `agent-session.ts`, `cache-warmer.ts` |
| Grok Build | load, resume / `x.ai/session/fork` | `_meta.systemPromptOverride` replaces the whole harness prompt (not usable without Grok's base); `_meta.rules` only on a new session | yes (`UpdateMcpServers`) | deferred | `fresh` with `_meta.rules` (to prove), else `compact` | xAI undocumented; cached read in `_meta`: bound | no (`auto_compact_threshold_percent` only, [settings](https://docs.x.ai/build/settings/reference)) | xai-org/grok-build (1.0.45 source; Codync checks 1.0.114: unverified) |
| Hermes Agent | load, resume / fork | none; its prompt is stored and rebuilt after `/compress` | yes, rebinds | deferred | `compact` (`/compress`) | `auto`: 5 min, then 1 h; read only | yes, cache-edge compaction after its keep-alives (always on), but only where its TUI or gateway polls it, not in ACP (`prompt_cache_lifecycle`); `compression.idle_compact_after_seconds` (off) compacts on the next message in ACP, not while idle | NousResearch/hermes-agent `gateway_server.py`, `agent/system_prompt.py`, `prompt_cache_lifecycle/` |
| goose | `session/load` / none advertised | `_goose/unstable/session/system-prompt/set` (`append`, keyed), applied on the next request | adds or replaces; dropping unverified | upfront | `reopen` (Codync's instructions move to the keyed append) | 5 min (no ttl); cache tokens only in `_goose` `message_usage` | no (`GOOSE_CACHE_TTL` only) | aaif-goose/goose `crates/goose/src/acp/server.rs`, `custom_requests.rs` |
| Factory Droid | CLI `-s`; ACP load unverified / `--fork` refused in acp-daemon | none: ACP `systemPrompt` listed as "Deferred" in its binary | unverified | deferred | `compact` (`/compress` moves to a new session with a summary) | `anthropicConversationCacheMode` 5m/1h/keepalive, default unknown: observed | no (`compactionTokenLimit` only) | [docs.factory.ai](https://docs.factory.ai); droid 1.37.0 binary strings |
| Amp | load, resume / none | none; AGENTS.md re-read after an hour idle | yes (new process) | upfront | `fresh` (Amp's own Handoff is the same idea) | undocumented; read and write reported: observed | no (Handoff instead) | tao12345666333/amp-acp `server.ts`, `turn-usage.ts`; ampcode.com docs |
| Auggie | load, resume / none | none; its prompt is rebuilt from files on reopen | yes | upfront | `fresh` (`/compact` over ACP unverified) | server-side, not visible; no cache fields: bound | no: compacts at turn end by tokens (`compaction.*`) | @augmentcode/auggie 1.3.0; docs.augmentcode.com/cli |
| Mistral Vibe | load, resume / fork | none; recorded until a model or agent switch | yes (HTTP only) | upfront | `fresh` (`/compact` keeps the prompt) | Mistral automatic, no TTL sent; read only: observed | no (source) | mistralai/mistral-vibe `vibe/acp/agent.py`, `core/system_prompt.py` |
| DeepSeek Harness | `session/resume` / none | profile persona only (config); rebuilt every step | yes | upfront (unverified) | `fresh` (`/compact` not over ACP) | DeepSeek disk cache, hours to days; none over ACP: bound | no (size, overflow or manual) | `@deepseek-ai/dsh` 0.2.2-rc.5 `dsh-acp/src/index.ts`, `session.ts` |
| Kiro CLI | load / fork (documented) | none over ACP; `_kiro/session/compact` takes instructions | yes, must be sent again | deferred | `compact` with the new profile as the instructions | undocumented; no cache fields: bound | no ([compaction](https://kiro.dev/docs/compaction)) | [kiro.dev ACP migration](https://kiro.dev/docs/cli/v3/acp-migration) |
| Devin | load / extension fork | none; rules at session start | yes | unverified | `compact` (`/compact`), else `fresh` | undocumented; keeps the cache warm itself; read and write in `_meta`: observed | no (changelog: size-based background compaction) | docs.devin.ai CLI changelog; `@cognition-ai/sdk` types |
| Qoder CLI | load, resume / fork | none over ACP (`--append-system-prompt` is a CLI flag only); its own prompt rebuilt in a new process (unverified) | yes (`dynamicMcpServers`) | unverified | `compact` (`compact`) | its gateway: server-side, unknown; read and write reported: observed | no (bundle: `auto`, `manual`, `reactive`, `recovery`) | `qodercli` 1.2.1 bundle |
| CodeBuddy Code | `session/load` (resume and fork built, not advertised) | none over ACP; CODEBUDDY.md/AGENTS.md re-read on a process restart | yes | deferred behind `ToolSearch` (default ambiguous) | `compact` (`/compact`) | `cache_retention: long` (1 h) on its own models, fixed per session; read and write reported | no, but compacts before the next message after an hour idle at 50%+ of the window, with no switch (release notes 2.155.0) | `codebuddy` 2.191.3 bundle and its docs; [codebuddy-workbuddy](../upstream-agents/codebuddy-workbuddy.md) |
| WorkBuddy | as CodeBuddy (its lite bundle) | as CodeBuddy | yes | as CodeBuddy | `compact` | as CodeBuddy | no, as CodeBuddy (same bundle; inferred) | `codebuddy-lite-wb.mjs` (not the app itself) |
| MiniMax Code | load, resume / fork | none over ACP; a new process starts its prompt fresh | yes, explicitly replaced | unverified | `compact` (its compaction uses a separate model once the cache is cold) | assumes 1 h for long retention, 5 min otherwise; read and write reported: observed | no: `compaction.modelMode: cache_expired` picks the model, never starts one | `mcode` 0.8.9 bundle |
| Junie | load, resume / fork | `_meta.jetbrains.air.customInstructions`, read only when a session is created and restored on resume | unverified | partly deferred (a capability filter, `enable_mcp`) | `fresh` with the new instructions in that `_meta` | default model on OpenAI with `prompt_cache_retention: 24h`; Anthropic 5 min; read and write reported | no (`compactIfNeeded`, by size) | Junie 4327.8 release |
| Cortex Code | load, resume / fork (1.2.70) | none over ACP (it picks prompt overrides by client name) | **no**: ignores `mcpServers` on new, load and resume, so Codync's servers never reach it (a gap today, now on [its page](../upstream-agents/cortex-code.md)) | upfront | `compact` (`/compact` re-sends its instruction files); MCP can't follow | server-side, unknown; read and write reported: observed | no (`autoCompactThreshold` only) | `cortex` 1.2.70 binary strings |
| Poolside | `session/load` (resume and fork present, not advertised) | none over ACP | unverified | upfront | `compact` (`/compact`) | requests no caching (estimates its provider's TTL from misses); read and write reported: observed | no (shows "Cache miss after N m idle") | poolsideai/pool README and CHANGELOG, `pool` 1.0.16 strings |
| Doubao | `session/load` / none | server-side prompt, none over ACP | yes (`openMcp`) | unverified | `compact` (its `compact` starts a new context section seeded with an excerpt) | server-side, invisible; no usage sent: bound | unverified: no package or docs found | installed `doubao` 2.39.1 runtime |

No agent is left without a route. Cline and Cortex Code take no MCP servers from Codync at all, a gap of their own
that a rebase can't close. An agent whose scenario fails stays on warm patches only until its route is fixed, with a `known` entry naming its upstream row.

Agents that keep their cache warm by themselves while a bot is idle, on the user's tokens: pi (`cacheWarming: idle`
by default), oh-my-pi (`providers.cacheWarming: idle`), Hermes (up to 3 keep-alives per message), Devin (a background
cache refresh), and Droid when set to `5m-1h-keepalive`. OpenCode's are off by default. The idle plan rejects
keep-warm pings ([option 5](idle-and-prompt-cache.md#options)): [decision 4](#decisions).

## Live TTL

The rule, the idle stop, idle compaction and rollover all key off one per-session record, kept in `kv` as
`cache.<bot>.<session>`:

- `warm_for` and `cold_after`: two bounds, not one value. The cache is certainly still there until `last_call +
  warm_for`, and certainly gone after `last_call + cold_after`. An exact signal makes them equal (Claude's usage: 5
  minutes or an hour). A provider default is a lower bound only (OpenAI GPT-5.6+: at least 30 minutes, and the idle
  plan measured Codex reading the cache after 107 and 345 minutes), so it sets `warm_for` and leaves `cold_after` at
  the provider's longest (24 hours). Turns tighten both: a turn that read the cache after a gap raises `warm_for` to
  that gap. One that wrote its context in full lowers `cold_after` to it only when its prefix was the one the last
  turn sent (no rebase, tool, server, model or compaction change in between, by the session's prefix fingerprint):
  a changed prefix writes in full whatever the TTL;
- `source` (**built**, `codync_mem::cache_ttl::Source`): `usage` (the turn's own usage says what it wrote), `limits`
  (the account's state says), `setting` (Claude Code's `FORCE_PROMPT_CACHING_5M`, `CLAUDE_CODE_PROMPT_CACHE_TTL`,
  `ENABLE_PROMPT_CACHING_1H`; pi's `PI_CACHE_RETENTION`, Qwen's `cacheRetention` and OpenCode's `cache.ttl` depend on
  the model the user picked, and Codex's `prompt_cache_ttl` is internal, set by nothing, so those are learned from
  turns instead), `default` (the provider's documented range, its longest as `cold_after`: Codex 30 minutes to a
  day, Kimi five minutes, Claude Code by its sign-in), `observed` (learned from turns), or `unknown`;
- `last_call`: the end of the session's last model call (its last turn's end), which a hit or write refreshes.

The expiry the [words](#words) name is `last_call + cold_after`: past it, the cache is gone. Per session, not per bot, since a thread, a group chat and the chat each have their own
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
   with the five-minute TTL). No other agent's account state was found to say this.
3. **The agent's setting**, read from what Codync starts it with (its environment), where the agent lets the TTL be
   set and it doesn't depend on the model (Claude Code's, above). Codync sets none of them ([idle and prompt cache, open question 7](idle-and-prompt-cache.md#open-questions)).
4. **The provider's default for the model**: OpenAI GPT-5.6+ at least 30 minutes (Codex sends no TTL), Anthropic's
   ephemeral marker without a `ttl` five minutes (OpenCode, Kilo, goose, Cline, pi, Vibe on Claude), CodeBuddy's own
   models an hour, Junie's default OpenAI model 24 h, Kimi five minutes ([every agent](#every-agent)). Built where the agent's provider is fixed (Codex, Kimi; Claude Code by its sign-in): where it follows the model the user picks (the Anthropic-marker agents, CodeBuddy, Junie), the session learns it from its turns.
5. **Observed** (today's rule, from turns 6–55 minutes apart): for agents that report cache reads, where nothing
   above applies (Copilot, Amp, Droid, Mistral Vibe, Qoder, MiniMax, Cortex, Poolside, Devin).
6. **Bound**, where the provider documents a longest life (24 hours: OpenAI's extended retention, Gemini's implicit
   cache). Otherwise `cold_after` stays unknown: Cursor, Auggie, Kiro, Doubao and Grok report no cache figures and
   document no TTL, and DeepSeek's disk cache can last days. An unknown `cold_after` is never a guess: a cold rebase
   waits for evidence that the cache is gone (a turn that read nothing from it after a gap, which sets `cold_after` to
   that gap), so it never throws a warm cache away. Until then their warm patches stay notes, which is what they get
   today. Their idle stop keeps today's fixed 30 minutes.

No agent reports the TTL of what it wrote over ACP, and the ACP `Usage` type has no field for it. Copilot's SDK
(`assistant.usage.cacheExpiresAt`), oh-my-pi and OpenCode know it but keep it to themselves. Claude Code's guess from
the sign-in goes: its usage says.

Consumers:

- **Pings** refresh the cache without a turn, so while an agent pings (Hermes and Devin always, a bot with *Keep the
  cache warm* on) `last_call` is not the last read: `cold_after` stays unknown there unless the agent says when it
  last pinged.
- **Cold rebase** reads the upper bound: cold = `now ≥ last_call + cold_after`, so it never throws a warm cache away.
  An agent with only a documented bound waits that long for one; one with an unknown `cold_after` waits for a cold
  read to set it.
- **Idle stop** (`lifecycle.rs` `idle_stop`) keeps its timers: 10 minutes where a reopened session reads the cache
  (`ResumeWarm`, Claude), since the cache, not the process, carries the next message. Elsewhere it reads the lower
  bound: `warm_for + 5 minutes` where `warm_for` is exact or learned, else today's fixed 30 minutes. A 24-hour bound
  never holds a process: that would keep an agent running a day for a cache the host can't see. An agent with idle
  compaction ahead still waits for it, as today.
- **Idle compaction** reads `warm_for`, at most an hour (it must run before the cache could expire, and a longer
  bound such as Codex's 30 minutes to a day never puts it off past an hour). **Rollover** reads `cold_after` (it
  starts over only once the cache is surely gone), falling back to today's five minutes where nothing is known, as
  now. Both move from the per-bot `cache.life.<bot>` to the per-session record, and the old key goes (no legacy key
  kept).
- **Turn usage log** (`turn usage` in `host.log`) adds `life` and `source`.

## Analytics

- `warm_patch`: `agent`, `kind`. Sent once per patch that went out.
- `cold_rebase`: `agent`, `route` (`reopen`/`compact`/`fresh`/`servers`), `reasons` (the kinds folded in, plus `servers`),
  `outcome` (`done`/`failed`/`skipped`), and with `skipped` `held` (`turn`/`queue`/`background`/`threads`/`adopted`).
- `turn_finished` adds `cache` (`read`: most of the input read from cache, `cold`: written in full, `none`: no cache
  figures), `cache_life`, `cache_life_source`, `patches`, and `rebased: true` on the first turn after a rebase. A
  rebased turn should be `cold`. A `read` one means it was rebased while the cache was still warm, which is the bug
  to watch.
- If the `warm-patch` scenario confirms the Claude re-render that was marked applied but ignored, its fix gets a
  *Bug fixes* insight ([fixing a bug](../features/analytics.md#fixing-a-bug)): `cold_rebase` on Claude by `route` and
  `outcome`, per app version.

## Verification

- Unit tests (`host/src/agent/bot/`, `host/src/chat/context.rs`, `host/crates/memory`):
  - a change while warm only appends (the prompt and server set sent on the reopen are the stored ones, and the
    message carries the `warm_patch`);
  - a cold bot at rest rebuilds (new prompt, ledgers reset, no patch on the message);
  - each hold blocks the rebuild: a running thread, detached background work, a queued turn, a bound not yet passed;
  - the safety rows still restart at once;
  - the live TTL: the hour bucket, the five-minute bucket, overage, the fallbacks in order.
- Fake agents (`host/tests/fixtures/`): a scripted ACP agent with `systemPrompt`, one with first-message
  instructions, and the Claude fake with `cache_creation`, through a host test that waits out a shortened TTL
  (`CODYNC_IDLE_STOP_SECS`, extended to the TTL for tests).
- Cloud CI (`tools/agent-upstream`, never an agent installed on this computer), every agent in `accepted.json` plus the
  ones the catalog offers that it doesn't run yet (Qoder, MiniMax, Poolside, Cortex and the others with no entry, added
  in the same change):
  - `warm-patch`: one turn, a profile change, a second turn with the cache still warm. The scripted model (aimock)
    sees the same system text and tools as the first request, and a `warm_patch` in the message.
  - `cold-rebase`: the same, with a test-only knob that puts the session's expiry in the past. The model sees the new
    description in the system text (`reopen`), or right after a summary (`compact`, `fresh`), and no `warm_patch`.
    The tools list follows the new server set.
  - For Claude, `warm-patch` also proves that `--system-prompt-snapshot off` with Codync's frozen prompt sends the
    same system bytes on a warm reopen (`--exclude-dynamic-system-prompt-sections` keeps Claude's own per-session
    parts out of it). If it doesn't, Claude takes the `compact` route.
  - The scripted model can't show a cache TTL (aimock has no cache), so the TTL signals are checked on recorded
    streams: Claude's `result.usage.cache_creation` in an adapter fixture, and the real-model job where a pinned model
    runs (`real: true`).
  - An agent that fails gets a `known` entry naming its upstream row and stays on warm patches until the row is gone.
- Measurement after release: `turn_finished` `cache` on rebased turns, per agent.
- e2e: the desktop Playwright and iOS Maestro flows that change a profile, memory and a connector, walked against
  the sandbox host (minimal e2e), since what the apps show doesn't change.

## Phases

One build, all of it, in four pull requests into `dev`, each through [after-code-change](../guides/after-code-change.md):

1. **The two settings** ([settings](#settings)): `idleCompaction` and `cacheWarming` on the bot, idle compaction
   freed from the threshold, each agent's pings turned off per process and the user's own config read
   (`codync-agent`), the switches on iOS, Android, desktop and the terminal UI next to *Summarize long chats*, the
   website's pictures of that panel, the user manual, analytics. The minor version bump goes here, with
   `codync-agent` raised.
2. **Live TTL**: Claude's adapter passes `cache_creation` on (`cacheWrites`), and Codex's keeps
   `cacheWriteInputTokens`. The overage signal, the per-session record with its two bounds and its sources per
   agent. Its consumers: idle stop, idle compaction, rollover. Analytics. `codync-mem` raised.
3. **Warm patch**: `Tag::WarmPatch` and `PatchKind`, the existing notes moved onto it, ledgers for computers and
   connectors (sharing the shape with the remote thread's `computers`), and a warm reopen sending the server set
   the session opened with.
4. **Cold rebase**: the rule in `ensure_session`, `context::rebase`, the routes and `Adapter::rebase_route` per agent,
   the Claude fix above, `restart_before_turn` split into *now* (safety, repair, tools on deferring agents, what the
   conversation is waiting on) and *at the rebase*. Codync's instructions move to a system-level channel where an
   agent offers one (Codex `developerInstructions`, Qwen `--append-system-prompt`, goose's keyed append, pi through
   Codync's own extension, Junie's `customInstructions`), each only with its scenario green. The `warm-patch` and
   `cold-rebase` scenarios in `tools/agent-upstream`, the missing agents added there, and upstream rows for what
   stays open (Cline's and Cortex's MCP gaps, any route a scenario refutes).

Docs move with each: [context and memory](../features/context-and-memory.md), [conversation runtime](../architecture/conversation-runtime.md),
[prompt format](../architecture/prompt-format.md), [idle and prompt cache](idle-and-prompt-cache.md) (its TTL table
moves here and its "unknown" rows are filled in), [analytics events](../reference/analytics-events.md), the upstream
pages. Only the settings change what the apps show; the bot's new fields are additive, so no `minApp`.

## Decisions

The maintainer decided on 2026-12-19:

1. **A tool given while the cache is warm: C.** Agents that defer MCP tools behind tool search take it now (the agent
   restarts into the same session before its next turn): Claude Code always, Codex when its model supports
   `tool_search`, and the others the [agent table](#every-agent) marks deferred once their `warm-patch` scenario shows
   the cache holds. Agents that load tools upfront get a warm patch, and the tool arrives at the cold rebase. A
   connection the bot itself requested (`request_connection`), or a tool the user turned on in answer to the bot's
   question in the same conversation, applies now on every agent.
2. **Agents whose history holds Codync's instructions: A, exactly.** A lossy route (`compact`, `fresh`) runs only when
   the cache is cold by `cold_after`, the bot is fully idle ([at rest](#the-rule)) and a warm patch other than memory
   is pending. A lossless route (`reopen`, `servers`) follows the same three conditions, so every rebase waits for
   all three.
3. **No rebuild right after a compaction**, unless the cache is cold by its TTL.
4. **Two new per-bot settings** ([settings](#settings)): idle compaction on its own switch, on by default; the
   agents' own keep-warm pings, off by default. The user's own agent config comes first.

## Settings

Both sit next to *Summarize long chats* in the chat's model panel, on every client (iOS, Android, desktop, terminal
UI), and are kept per bot (its threads follow the bot, as with `compaction`).

### Compact while idle

- Bot field `idleCompaction` (bool, default `true`, labelled recommended). Today idle compaction runs only under
  Early or a size: Auto, the default, has none. With this switch it no longer depends on the threshold. Under Auto
  the agent still compacts on its own at its limit, and idle compaction also runs before the cache goes cold when the
  context is large: over Early's 100k (`codync_mem::compaction::Conversation::large`), or past a size the user set.
- When: as today, once per stretch of idle, in the agent still running, before the cache's `warm_for` ends (five
  minutes before an hour, as now). Only where the cache lives at least 30 minutes, since a five-minute cache expires
  before it pays off.
- Off: no idle compaction, and the agent doesn't wait past its idle stop for one.
- **The agent's own idle compaction** ([every agent](#every-agent), *Own idle compaction*): the switch drives the
  agent's own where it runs in the mode Codync drives it in, and Codync's only where it doesn't, so no session is
  compacted twice (`codync_agent::idle_compaction`, `agent::idle_compaction`). Of the four agents that have one, only
  OpenCode's runs there (experimental, off by default). Claude Code's runs in its terminal, VS Code and desktop app
  only (not `-p` or the SDK, per its docs), oh-my-pi's in its TUI only, and Hermes' where its TUI or a gateway polls
  it, so for those Codync compacts, and Claude Code's is turned off in Codync's session settings (it is on by default,
  and also summarizes on resume). If a cloud CI run later shows Claude Code's running under stream-json, the switch
  drives it there instead.
- **The user's own config comes first**: a value the user set for the agent's own (Claude Code's `idleCompaction`,
  oh-my-pi's `compaction.idleEnabled`, OpenCode's `experimental.idle_compaction`) is the setting's value, shown
  read-only with `idleCompactionFrom: "agent"`, and Codync adds nothing over it. On there, where the agent's own
  doesn't run in Codync's mode, Codync does the compacting the user asked for.
- Not idle compaction, so left alone: CodeBuddy's compaction before the next message after an hour idle, and Hermes'
  `idle_compact_after_seconds` in ACP. Both run only when a message arrives and need the context still large, which
  Codync's compaction before the cache went cold has already made small.
- Analytics: `bot_updated` lists `idleCompaction` in `fields` and adds `idle_compaction` (its new value, as `turbo`
  does); `context_compacted` with `when: idle` gains `threshold: off` (Auto, `Threshold::kind`).

### Keep the cache warm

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
| OpenCode | `warming` (off) | `opencode.json(c)`, user and project, or a model's `cache.warming` | nothing to do (off by default); On sets `warming: true` through `OPENCODE_CONFIG_CONTENT` | `config/warming.ts`, `plugin/warming.ts` |
| Hermes | none: keep-alives always on for ACP sessions | only `prompt_caching.cache_ttl: off`, which turns caching off altogether | none | developer guide, `prompt_cache_lifecycle/edge.py` |
| Devin | none documented: the policy comes from Devin's server | none | none documented (an undocumented `DEVIN_CACHE_KEEPALIVE_MAX_PINGS` in the binary is not used) | changelog v3000.6.14 |

  Off by default holds wherever Codync can turn them off. Hermes and Devin can't be (a reading of the decision, not
  part of it), so they show the switch on and read-only, "<agent> keeps its own pings and has no setting to turn them
  off", with a row each in [upstream agent bugs](../upstream-agents/README.md). Each Off route is checked by a cloud
  CI scenario before it ships; one that fails there moves its agent to the read-only rows.
- **The user's own config comes first**: when the agent's own settings set the pings (on or off), or a cache TTL, or
  an idle behavior, Codync doesn't override it. The bot's JSON carries `cacheWarmingFrom: "agent"` with the value it
  read. The apps show the switch read-only with "From your <agent> settings", as they show the agent's own compaction
  size beside Auto.
- Analytics: `bot_updated` lists `cacheWarming` in `fields` and adds `cache_warming` (its new value); a new
  `cache_warming_applied` at each agent start for an agent that has pings: `agent`, `state` (`off`/`on`), `from`
  (`bot`: the switch, `agent`: the user's own config).

