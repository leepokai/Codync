# Warm patch and rebase

**Status: built, all five phases** ([phases](#phases); decided 2026-12-19; the whole design approved 2026-12-20, explained with its reasons and
worked examples in [agent prompt and cache](../architecture/agent-prompt-and-cache.md)). The [decisions](#decisions) cover each agent and the live cache lifetime (TTL).
The rebase has one trigger across agents: the bot at rest, something to fold, and its cache about to expire or gone.

## Words

| Term | Meaning |
|---|---|
| **warm patch** | While a session's prompt cache is warm, a change to what Codync put in its context (instructions, memory index, profile, computers, connectors, settings) reaches the agent only as a note with its next message: memory, memory switches, computers and connectors before the message, the profile and the instructions after it. A note is one `<warm_patch kind="…">` element built by `host/src/prompt`. The system prompt and tool list stay byte for byte as the cache holds them. |
| **rebase** | The one action that rebuilds what was fixed at session start: always the same sequence: the agent's own compaction (its compact command, `codync_agent::compaction::command`) with everything old unchanged, then the agent stopped and started with the latest system prompt, Codync instructions and MCP server set, resuming the session, and the next message carrying the latest instructions marked as replacing; for an agent with no compact command, a new session seeded with a summary (Codync's carry). The warm patches since are folded in, and the session's ledgers are reset to the new opening. The same for every agent. |
| **rebase condition** | When the rebase runs: the bot at rest, something to fold (a warm patch other than memory, or a context past the idle-compaction size), and its time come: the cache about to expire (past `warm_for` minus five minutes) or already gone (past `cold_after`), or for the size the bot's own [idle time](#compact-while-idle). Checked whenever its inputs change, and run at the first moment it holds: before the cache expires where the bot sits idle, else before the next turn. It replaced idle compaction. |
| **cache expiry** | When the provider drops the cached prefix: the session's last model call plus the TTL of what that call wrote ([live TTL](#live-ttl)). A hit refreshes the TTL on every provider that documents one, so the last call counts, not the first. |

These go into the shared names table ([file structure](../architecture/file-structure.md#names)).

## Sources this plan relies on

- [Idle stop and the prompt cache](idle-and-prompt-cache.md): `CacheTtl` (`host/crates/memory/src/cache_ttl.rs`, which
  replaced `CacheLife`), `Actor::cache_ttl` (`host/src/agent/bot/cache_ttl.rs`), the idle stop
  (`host/src/agent/bot/lifecycle.rs`), the background-work hold (`host/src/agent/bot/background_work.rs`), and idle
  compaction (`host/src/agent/bot/compaction.rs`, then `codync_mem::compaction::while_idle`), which the rebase
  replaced (`host/src/agent/bot/rebase.rs`, `codync_mem::compaction::Idle`).
- `codync_agent::compaction::command` (the agent's compact command: `/compact`, `/compress` or `/summarize` from the
  commands it lists, Kilo's unlisted `/compact`; Claude Code's and Codex's through their native adapters) and
  `agent::fallback::carry` (the summary a new session is seeded with).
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

## What held before this plan

What this plan started from (the rebase changed the last two points); Codync already kept much of a session
append-only:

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
- **Idle compaction and the folding-in are two things.** Idle compaction summarizes a large idle chat before its cache
  expires, but keeps the instructions and servers the session opened with; only a new session gets a fresh opening.

One finding from this research: Claude Code keeps the system prompt it recorded on a session's first request, also
after `--resume`. A new `--append-system-prompt` takes effect only after a compaction or in a new conversation
([prompt caching: resuming a session](https://code.claude.com/docs/en/prompt-caching)). By those docs, the re-render
`context::invalidate` asks for (after the move from the old memory) wouldn't reach a resumed Claude session, while
`mark_applied` records it as applied and resets `announced`, dropping a profile change that session hadn't heard.
The rebase needs no answer to that: Claude Code switches to the current prompt after a compaction, which is what the
rebase runs, and `mark_applied` is set only then.

## The rule

Every change to what a session opened with goes one way: appended while the cache is warm, folded in by the rebase
when one condition holds. One check, one code path.

1. **Warm patch, always first.** Every change since the session's opening that it hasn't heard goes with the next
   message as `<warm_patch>` elements, one per kind: memory, memory switches, computers and connectors before the message, the profile and the instructions after it. The prompt and tool list stay as the session opened with
   them.
2. **Rebase when all three hold:**
   - the bot is [at rest](#at-rest);
   - there is something to fold: a warm patch other than memory waits, or the context is past the
     [idle-compaction size](#compact-while-idle);
   - its time has come. A warm patch's is by the cache: about to expire or already gone, past `warm_for` minus five
     minutes, or past `cold_after` ([live TTL](#live-ttl)). The size's is the user's own idle time, else the
     recommended one: the same moment before the cache expires, or, for a cache not sure to last 30 minutes, the first
     turn to begin in the chat once it is gone.

   The host checks it whenever its inputs change: a turn ends, background work ends, a thread ends, a warm patch is
   added, the host or the computer wakes, a message arrives, another turn is about to begin in the chat, and on the
   bot's idle tick as the clock passes `warm_for` or the user's own time. It runs the [rebase](#the-rebase) at the first moment the condition holds; when a message is what made
   it hold, before that message's turn (`ensure_session`), and the message waits for it.

Held at the right moment, the cache is still warm, so the summary reads it and the user finds a small, current
session on their return. The same check covers what that moment can miss, with nothing extra: a computer asleep
through the expiry, a bot busy until after it, a change made while the cache was already cold, and a host restart
all find the condition true at the next change or message. An agent whose TTL is only a documented bound rebases
once a message arrives past that bound. An agent whose `cold_after` is unknown and whose `warm_for` is not known
never finds its cache expiring, so it stays on warm patches until a turn teaches its TTL ([live TTL](#live-ttl)).

Bounds on the moment, not extra rules: the warm side needs a `warm_for` of at least 30 minutes (a five-minute cache
expires before it pays off: there a waiting patch goes once it is cold, and a large context as a turn comes back, since
a summary written into a cold cache saves nothing until someone needs the chat) and reads at most an hour of it (a
longer bound never holds a process). An agent stopped by its idle stop is started for it, since the rebase starts a new process anyway, and
stops again at its next idle stop. A rollover due (`rollover_due`: a large conversation long gone cold, its handoff
card) goes first, since its new session is rendered fresh. Once a rebase ran, its session is new: nothing waits, so
the condition can't hold again until something changes. A rebase that failed (the agent didn't start, its compact
command errored) is not tried again on the same inputs: the attempt is recorded before it starts with what it saw
(the pending patches and the last turn), as `idle_compacted` does today, and only a new input (another patch, a turn,
a message) lets the check run it again. The unit tests cover that path.

Memory alone never triggers it: a memory patch is a line pointing at the files, and the bot reads memory when it
matters. *Compact while idle* switches this condition ([settings](#compact-while-idle)); off, nothing rebases on its own,
and the session is rebased only when the user compacts by hand or the *Summarize long chats* threshold compacts it
([every compaction](#every-compaction-is-a-rebase)).

A warm reopen (the agent stopped by its idle stop while the cache still holds, which Claude does after 10 minutes)
sends the server set the session opened with, not the current one: names, commands and arguments as recorded, with
ports and tokens filled in fresh. Today it sends `mcp_servers()` as it is now, so any drift (a connector, `.mcp.json`
edited on disk, a renamed clash) lands on the first warm reopen and costs a cache write on agents that load tools
upfront. A server the session opened with that is gone by the reopen (a connector paused or turned off) changes its
tool list whatever is sent, so that reopen sends the current set, which becomes its record.

**Cold** means the [cache expiry](#live-ttl) has passed: now ≥ the session's last model call + `cold_after`. A cache
already lost another way also counts as cold: a model switch, fast mode on or off, an agent upgrade. An unknown
`cold_after` is never cold.

### At rest

The existing hold set, and a compaction of the agent's own:

- the bot's `at_rest()` (minus the turn a message is about to start): no other turn running, nothing queued
  ahead of it, no open approval or question, no group or workflow turn active, no cancel pending;
- no background work in its agent (`background_work`, `runs_in_background`, the check
  `restart_when_free` already does; a large context is then
  [compacted beside it](../features/context-and-memory/compact-beside-work.md)). On Windows, which has no sessions, the job's processes are judged by what they
  are: the process Codync started and the agent its `cmd.exe` runs never count, anything else that starts nothing
  does (a dev server, alive or orphaned), so the rebase never stops a user's dev server (#1343). What Codex runs under
  Codync's adapter, that [reports](../architecture/native-adapters.md#commands-codex-leaves-running). An agent behind a
  launcher of its own (an npm shim) whose MCP servers have all gone still counts as busy and waits
  until it starts again;
- none of the bot's threads working (`work` tasks in `working` or `needsYou`). Their sessions
  are their own; a rebuilt chat would describe them anew while they still report into the old picture.
- no adopted agent waiting to be replaced while it holds work (`restart_when_free`);
- no compaction the agent began by itself with no turn running (`agent_compacts`; waited for ten minutes at most).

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
| 1 | Memory files change (the bot's, shared, dreaming, an edit on the computer) | the `bot_memory` index and `MEMORY.md` the opening holds | messages | `<memory_update>` line on the next message | warm patch `memory` (same line); the next rebase renders the opening at the current revision |
| 2 | Shared memory turned on or off for the bot | the memory section | messages | one line, `memory::shared_switched` | warm patch `memory_switch`; folded in |
| 3 | Name, description, skills, projects, project settings line | `agent_profile`, `bot_skills` | messages | `<agent_profile_update>`, only the changed parts | warm patch `profile`; folded in |
| 4 | Lead role given or taken | the profile, and the `chat` server's `--lead` tools (`open_plan`) | messages; tools stale | profile update only; the tool stays as the session opened with it | warm patch `profile`; the rebase opens the `chat` server with the current `--lead` |
| 5 | A host update adds or changes a paragraph of the instructions (`context::Missing`, `PRECEDENCE`) | `codync_instructions` | messages | told once (`codync_note kind="instructions"`), `PRECEDENCE` with every message | warm patch `instructions`; folded in |
| 6 | Instructions re-rendered after the memory move (`context::invalidate`) | the whole prompt | system | re-rendered on the next turn, warm or not; a resumed Claude ignores it and its profile updates are lost (above) | becomes a pending rebase (idle, else cold) |
| 7 | A connector turned on or off for the bot | MCP set | tools (deferred on Claude Code: none) | agent restarts before its next turn, reopening with the new set | off: now, a safety boundary (the tools go); on: [decision 1](#decisions) |
| 8 | A connector the bot asked for is set up (`request_connection` completes) | MCP set | tools | restart before the next turn, "Continue your work" note | as 7 "on", [decision 1](#decisions) |
| 9 | A connector the bot has is edited (credentials) | its proxy process; tools usually the same | none, when the tools are the same | restart before its next turn | unchanged: the restart keeps prompt and tools, so it is cache-safe |
| 10 | A connector paused or back (`market::unavailable`) | MCP set | tools | left out of new sessions; back through `RefreshTools` | warm patch `connectors` ("paused", "back"); folded in at the rebase |
| 11 | Computer use turned on or off (`cfg.computer`) | the computer MCP server | tools | restart before the next turn | as 7 |
| 12 | Remote computers turned on or off (plan A) | the `<computers>` block; the `remote` server's tools are stable | messages | being built as an update note | warm patch `computers`; the `<computers>` block rendered anew at the rebase |
| 13 | Team management turned on or off (`manage_team`) | the `manage` server | tools | restart | as 7 |
| 14 | Codync's memory turned on or off | the `memory` server (always loaded) and the memory section | tools, system | restart | off: now (the user withdraws it); on: as 7 "on" |
| 15 | The harness's own memory kept or not (`own_memory::kept`) | what the agent reads at start (its own memory prompt) | system (the agent's) | restart; resumes, or a new session if it can't | waits for the rebase (warm patch `settings`); a new session where it can't resume stays as today |
| 16 | Claude Code's session messaging (`agent_messaging`) | the agent's settings | none known | restart | waits for the rebase |
| 17 | The project's agent settings linked or not (`.mcp.json`, links) | MCP set, links | tools | restart | as 7 |
| 18 | The size the agent compacts at (`agent_compact_at`) | the agent's settings | none | restart | waits for the rebase |
| 19 | Turbo crossed, the sandbox, folder trust | the process's permission boundary | none | restart | unchanged: safety, applied now |
| 20 | Sign-in replaced, a cloud computer's keeper restarted | the process's credentials | none | restart (`restart_stale`, `keeper_restarted`) | unchanged: prompt and tools stay, so it is cache-safe |
| 21 | Model, folder, agent or another login | a new session (or a model switch, which has its own cache) | all | restart with a recap | unchanged: a new session is a fresh render. The cache is cold by definition, so a switch inside the session counts as cold for the rule |
| 22 | Fast mode, effort (where they keep separate caches) | the live session | cache lost | set on the live session | unchanged; the next turn counts as cold for the rule |
| 23 | An agent dropped Codync's servers (OpenCode, `ServersLost`) | MCP set | tools | restart, reopening with them | unchanged: a repair |
| 24 | A compaction | the conversation layer | messages | patches sent again after it | every compaction Codync triggers (manual, threshold, idle) is a rebase ([every compaction](#every-compaction-is-a-rebase)); the agent's own mid-turn compaction at its limit can't be: patches sent again after it, as today, and the condition applies once the turn ends |
| 25 | Rollover (a large conversation gone cold, or long away) | a new session from a handoff | all | handoff card | unchanged, and it goes before a rebase |
| 26 | *New session*, `/new` | a new session | all | fresh render | unchanged |
| 27 | A thread's or group chat's session, a workflow step's | each has its own snapshot | as above | as above | no rebase; a thread is [compacted beside its work](../features/context-and-memory/compact-beside-work.md) |
| 28 | A host update changes Codync's own MCP tool descriptions or server instructions | tools | tools | the next process start loads them; on a warm reopen (after the idle stop) a cache write on agents that load tools upfront | unavoidable, since the old host's servers are gone: a host update counts as a cold point for the rule, and the next rebase folds whatever else waits |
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

## The rebase

### Every compaction is a rebase

Compaction and rebase are one operation (2026-12-20). Every compaction Codync triggers runs the
[sequence below](#the-rebase), whoever starts it:

- the user's manual compaction (the button, or `/compact` typed in the chat);
- the *Summarize long chats* threshold at a turn's end (`codync_mem::compaction::at_turn_end`);
- the idle one, by [the rule](#the-rule), [at rest](#at-rest).

*Cost*: the extra over a plain compaction is writing tools and system once more (a few thousand tokens), small next
to the compaction itself, and it folds every pending warm patch. The compactions Codync can't make a rebase are the
agent's own: the automatic one mid-turn at its context limit, inside an agent that can't be restarted mid-turn, and
one it runs by itself [between turns](../features/context-and-memory.md#a-compaction-at-rest). After either, the normal
[condition](#the-rule) applies; the warm patches are sent again, and they wait to be folded in.

### The sequence

One action, the same sequence for all 31 agents, every time: no step is skipped because nothing changed (no "restart
only if the servers or instructions changed"). The order keeps the summary on the warm cache: compact with everything
old, and only then start with the new. A restart with new servers before the compaction would break the cache on
agents that load tools upfront, and the compaction would pay full price for the whole history; after it, the new
prefix (tools, instructions, summary) is written once.

1. **Compact, with everything old unchanged**, by the agent's own command (`codync_agent::compaction::command`), in
   the session as it opened: the prompt and server set it recorded (an agent stopped by its idle stop is reopened warm
   with that set, [the rule](#the-rule)), so the summary request sends the cached prefix and reads the history from
   the cache. As idle compaction does today: a hidden turn, dreaming first, then the command with Codync's keep-list
   where it takes one. The agent's summary replaces the history, and with it the old first-message `<bot_profile>`.
2. **Stop the agent process** (`kill_agent`), always.
3. **Start it with the current launch settings and resume the session**: the latest server set (`mcp_servers()`,
   rendered fresh) and the latest render of Codync's instructions on the agent's own system channel where it has one
   (Claude Code's `--append-system-prompt`, Codex's `developerInstructions`, which Codync's Codex adapter starts
   passing in this phase, an agent's own equivalent). Reopen the
   session with that server set by `session/resume` where the agent offers it, else `session/load`: Codync keeps its
   own transcript and drops the replay (`drop_replay`), so the replay `session/load` sends is wasted work
   (`acp::Capabilities::reopen` today prefers load except on `agy acp`; it changes to resume first). Almost every
   agent takes `mcpServers` on a reopen in a new process (ACP: "Agents SHOULD connect to all MCP servers specified" on
   `session/load`, [session setup](https://agentclientprotocol.com/protocol/v1/draft/session-setup.md)); several only
   add servers inside a process they already run, so the restart is what makes the set current. Only the summary is
   behind the new prefix now, so the next turn writes little. Claude Code records the system prompt again on the
   first request after a compaction ([prompt caching](https://code.claude.com/docs/en/prompt-caching)), so it takes
   the new one there (the `rebase` scenario shows it).
4. **The next message starts with the latest instructions**: the fresh `<bot_profile>`, marked as replacing earlier
   ones, for agents whose Codync instructions live in the first message, as after any compaction today
   (`Instructions`).

**No compact command**: a new session (`session/new`) on a started agent with the current launch settings, seeded
with Codync's carry (`agent::fallback::carry`, the summary, as after a move to another agent) in place of steps 1 and
3's resume; the old session closes. Either way, the ledgers ([above](#at-rest)) and the TTL record reset (the new
prefix is written in full on the next turn).

No other path: no lossless reopen with a new system prompt, no `--system-prompt-snapshot off`, no exception for a short
conversation. The compaction is lossy by nature; that is the price of one action that works on every agent, and the
moment before expiry keeps it cheap. Where an agent keeps parts of its own prompt that a compaction re-bases (oh-my-pi's head,
OpenCode's instructions, Hermes after `/compress`), those come along for free.

## Every agent

Researched 2026-12-19 from each agent's official docs, its source at the default branch where it is public, and
else its published package or binary read as text (the weakest source, marked as such). No agent was installed or
run on this computer; *unverified* marks what no source states. The table keeps only what the rebase needs:
*Rebase* is the agent's compact command (found at run time from the commands it lists,
`codync_agent::compaction::command`; the column says what the research found), or *fresh* (a new session seeded with a
summary). *Servers* is whether a reopen in a new process takes Codync's `mcpServers`. *TTL* is how the host learns it
([live TTL](#live-ttl)); what each provider states of its cache, with its words and the day they were read, is in
[prompt caches](../reference/prompt-caches.md) and corrected this column on 2026-12-22.

| Agent | Rebase | Servers on reopen | TTL | Sources |
|---|---|---|---|---|
| Claude Code | `/compact` (native adapter); then Claude Code switches to the current system prompt | yes (`--mcp-config` each launch; servers added later come as deferred tools) | **exact**: `result.usage.cache_creation.ephemeral_5m/1h_input_tokens` (main loop only; subagents in `modelUsage`); `isUsingOverage` in the rate-limit event | [CLI reference](https://code.claude.com/docs/en/cli-reference), [prompt caching](https://code.claude.com/docs/en/prompt-caching), [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking); `native/claude/launch.rs`, `session.rs` |
| Codex | `thread/compact/start` (native adapter) | yes (`config` `mcp_servers.*`) | no TTL field; server default (≥30 min on GPT-5.6+, Codex sends no `prompt_cache_ttl`); usage has `cachedInputTokens` and `cacheWriteInputTokens` (Codync drops the write) | openai/codex `ThreadResumeParams.ts`, `core/src/session/mod.rs`, `client.rs`, `spec_plan.rs` |
| Cursor | fresh | sent; honoured on load unverified | unknown, and no usage events at all: bound | [cursor](../upstream-agents/cursor.md); forum.cursor.com |
| GitHub Copilot | `/compact` | yes ("provide MCP servers when starting or loading sessions") | **exact** after a write whose provider names the time: its `assistant.usage` event, sent over ACP to a client that asks (`cachePolicyTtlSeconds`, `cacheExpiresAt`); it picks Claude's time per call; its answer's cached read/write count the session so far. Else observed from the event's first call (Gemini: bound, 24 h) | github/copilot-cli `changelog.md`; github/copilot-sdk docs |
| Gemini CLI | fresh | yes, merged over settings | Gemini implicit, best effort up to 24 h: bound | gemini-cli `acpSessionManager.ts`, `core/src/core/client.ts`; [caching](https://ai.google.dev/gemini-api/docs/caching) |
| Google Antigravity | `/compact` where it lists it, else fresh | unverified | no page states one, and it offers Claude too: observed | [antigravity](../upstream-agents/antigravity.md); antigravity.google CLI docs |
| Qwen Code | `/compress` | yes (new process) | with a key `cache_control` 5 min, 1 h with `cacheRetention` for Claude and `qwen4*`; none on its subscription; read tokens only | qwen-code `acpAgent.ts`, `core/client.ts`, `dashscope.ts` |
| Kimi Code | `/compact` | yes (new process; a fork ignores them) | Kimi's API 5 min; its own sign-in states none: observed; no cache fields over ACP | MoonshotAI/kimi-code `server.ts`, `profileService.ts`; [context caching](https://platform.kimi.ai/docs/guide/context-caching) |
| Kilo | `/compact` (unlisted) | in a new process (adds only inside one) | ephemeral 5 min; read and write reported | Kilo-Org/kilocode `acp/service.ts`, `session/prompt.ts`, `instruction.ts`, `transform.ts` |
| Cline | fresh | **no**: ACP `mcpServers` are ignored altogether, a gap today too ([cline](../upstream-agents/cline.md)) | 5 min on Anthropic routes; no usage over ACP: bound | cline `apps/cli/src/acp/acpAgent.ts`, `session-updates.ts` |
| OpenCode | `/compact` | in a new process (adds or replaces inside one) | 5 min unless the model sets `cache.ttl`; read and write reported | anomalyco/opencode `cli/src/acp/service.ts`, `sessions.ts`, `session/projector.ts`, `cache-policy.ts` |
| Pi | `/compact` | only at start (`CODYNC_PI_MCP_SERVERS`): restart | 5 min, 1 h with `PI_CACHE_RETENTION=long`; its own output counts what it wrote for an hour (`cacheWrite1h`), pi-acp drops that; no cache fields over ACP: default | pi-acp `src/acp/agent.ts`; earendil-works/pi `agent-session.ts`, `docs/settings.md` |
| oh-my-pi | `/compact` (its own head re-bases too) | yes, replaces the whole set | short, 1 h on Anthropic OAuth; read and write reported | can1357/oh-my-pi `acp-agent.ts`, `agent-session.ts`, `cache-warmer.ts` |
| Grok Build | `/compact` where it lists it, else fresh | yes (`UpdateMcpServers`) | xAI undocumented; cached read in `_meta`: bound | xai-org/grok-build (1.0.45 source; Codync checks 1.0.117: unverified) |
| Hermes Agent | `/compress` | yes, rebinds | `auto`: 5 min, then 1 h; its gateway says until when (`prompt_cache_warm_until`), its ACP adapter drops that; read only, counted over the session so far, so its turns show nothing | NousResearch/hermes-agent `gateway_server.py`, `agent/system_prompt.py`, `prompt_cache_lifecycle/` |
| goose | `/compact` where it lists it, else fresh | adds or replaces; dropping unverified | 5 min, 1 h with `GOOSE_CACHE_TTL=1h`; cache tokens only in `_goose` `message_usage` | aaif-goose/goose `crates/goose/src/acp/server.rs`, `custom_requests.rs` |
| Factory Droid | `/compress` (moves to a new session with a summary) | unverified | `anthropicConversationCacheMode` 5m/1h/keepalive, default undocumented: observed | [docs.factory.com](https://docs.factory.com/sdk/typescript-migration-0-12.md); droid 1.37.0 binary strings |
| Amp | fresh | yes (new process) | undocumented; its stream splits writes by TTL, amp-acp drops the split: observed | tao12345666333/amp-acp `server.ts`, `turn-usage.ts`; ampcode.com docs |
| Auggie | fresh | yes | server-side, not visible; no cache fields: bound | @augmentcode/auggie 1.3.0; docs.augmentcode.com/cli |
| Mistral Vibe | `/compact` (it keeps its own recorded prompt; Codync's profile goes with the history and comes back fresh) | yes (HTTP only) | Mistral automatic, no TTL sent; read only: observed | mistralai/mistral-vibe `vibe/acp/agent.py`, `core/system_prompt.py` |
| DeepSeek Harness | fresh | yes | DeepSeek's disk cache, hours to days; 0.3.0-rc.4 also runs other makers; none over ACP: unknown | `@deepseek-ai/dsh` 0.2.2-rc.5 `dsh-acp/src/index.ts`, `session.ts` |
| Kiro CLI | `/compact` where it lists it, else fresh (its `_kiro/session/compact` is an extension method Codync doesn't call) | yes, must be sent again | undocumented; no cache fields: bound | [kiro.dev ACP migration](https://kiro.dev/docs/cli/v3/acp-migration) |
| Devin | `/compact` | yes | undocumented; keeps the cache warm itself; read and write in `_meta`: observed | docs.devin.ai CLI changelog; `@cognition-ai/sdk` types |
| Qoder CLI | `/compact` | yes (`dynamicMcpServers`) | its gateway: server-side, unknown; read and write reported: observed | `qodercli` 1.2.1 bundle |
| CodeBuddy Code | `/compact` | yes | 1 h on its Claude models, unless `CODEBUDDY_DISABLE_PROMPT_CACHING_1H=1`; read and write reported | `codebuddy` 2.191.3 bundle and its docs; [codebuddy-workbuddy](../upstream-agents/codebuddy-workbuddy.md) |
| WorkBuddy | `/compact` | yes | as CodeBuddy | `codebuddy-lite-wb.mjs` (not the app itself) |
| MiniMax Code | `/compact` | yes, explicitly replaced | assumes 1 h for long retention, 5 min on Messages routes with a key of one's own; read and write reported: observed | `mcode` 0.8.9 bundle |
| Junie | fresh | unverified | default model on OpenAI with `prompt_cache_retention: 24h`; Anthropic 5 min (neither in its docs): observed; read and write reported | Junie 4327.8 release |
| Cortex Code | `/compact` | **no**: ignores `mcpServers` on new, load and resume, so Codync's servers never reach it (a gap today, now on [its page](../upstream-agents/cortex-code.md)) | server-side, unknown; read and write reported: observed | `cortex` 1.2.70 binary strings |
| Poolside | `/compact` | unverified | requests no caching (estimates its provider's TTL from misses); read and write reported: observed | poolsideai/pool README and CHANGELOG, `pool` 1.0.16 strings |
| Doubao | `/compact` (its compact starts a new context section seeded with an excerpt) | yes (`openMcp`) | server-side, invisible; no usage sent: bound | installed `doubao` 2.39.1 runtime |

Cline and Cortex Code take no MCP servers from Codync at all, a gap of their own that a rebase can't close
([cline](../upstream-agents/cline.md), [cortex-code](../upstream-agents/cortex-code.md)). An agent whose `rebase`
scenario fails stays on warm patches only until it is fixed, with a `known` entry naming its upstream row.

Agents that keep their cache warm by themselves while a bot is idle, on the user's tokens: pi (`cacheWarming: idle`
by default) and oh-my-pi (`providers.cacheWarming: idle`), both for a few providers and large contexts only, Hermes (up
to 3 keep-alives per message; none on Responses API routes, nor on unpriced and subscription ones), Devin (a background
cache refresh), and Droid when set to `5m-1h-keepalive`. OpenCode's are off by default. The idle plan rejects
keep-warm pings ([option 5](idle-and-prompt-cache.md#options)): [decision 4](#decisions).

## Live TTL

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
  [prompt caches](../reference/prompt-caches.md); looked up anew each time, never kept), or `unknown`. Each is a module
  of its own in `host/src/agent/bot/cache_ttl/`, and what reads the record reads the bounds, never the source;
- `last_call`: the end of the session's last model call (its last turn's end), which a hit or write refreshes.

The expiry the [words](#words) name is `last_call + cold_after`: past it, the cache is gone. Per session, not per bot, since a thread, a group chat and the chat each have their own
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
   set and it doesn't depend on the model (Claude Code's, above). Codync sets none of them ([idle and prompt cache, open question 7](idle-and-prompt-cache.md#open-questions)).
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
   and dates ([prompt caches](../reference/prompt-caches.md)). An agent and model have a route there only where the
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
  rebase ahead waits for it, and one already stopped is started for it ([the rule](#the-rule)).
- The warm side reads `warm_for`, at most an hour (it must run before the cache could expire). **Rollover** reads `cold_after` (it
  starts over only once the cache is surely gone), falling back to today's five minutes where nothing is known, as
  now. Both move from the per-bot `cache.life.<bot>` to the per-session record, and the old key goes (no legacy key
  kept).
- **Turn usage log** (**built**: `turn usage` in `host.log`) adds `life_min` (the session's `warm_for` after the
  turn, in minutes) and `source`, in the bot's own chat.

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

## Phases

One build, all of it, in pull requests into `dev`, each through [after-code-change](../guides/after-code-change.md):

1. **Built: the two settings** ([settings](#settings)): `idleCompaction` and `cacheWarming` on the bot, freed from the
   threshold, each agent's pings turned off per process and the user's own config read (`codync-agent`), the switches
   on iOS, Android, desktop and the terminal UI next to *Summarize long chats*, the website's pictures of that panel,
   the user manual, analytics. What stands is on [context and memory](../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction).
   Since phase 5 the switch turns the idle rebase on or off. Not built with it: the cloud CI
   scenarios that check each agent's Off route (`tools/agent-upstream` has none), so pi's and oh-my-pi's Off and
   OpenCode's On are read from their source, not seen in a run; OpenCode's `idle_compaction` running in ACP is
   unverified by a run as well.
2. **Built: live TTL** (#1331): Claude's adapter passes `cache_creation` on (`cacheWrites`), and Codex's keeps
   `cacheWriteInputTokens`. The overage signal, the per-session record with its two bounds and its sources per
   agent. Its consumers: idle stop, idle compaction, rollover. Analytics. `codync-mem` raised.
3. **Built: what the switch says**: the *Compact while idle* row says what runs: "On · Codync runs <agent>'s own
   /compact" (or "a new session with a summary"), "Off", and "From your agent's settings" where the user's own config
   decides ([settings](#compact-while-idle)), on every client and the website, from the bot's `idleCompactionVia`;
   the agents' self-triggered idle compaction kept off in Codync's launch even where the user turned it on (their
   value is the switch's, run through the agent's own command). What stands is on [context and memory](../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction).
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
   the size it compacts at, its own memory where it resumes), the `settings` reason; a change waits only where a rebase can come (`Actor::can_rebase`: the bot's own chat, *Compact while idle* on, a cache that ends within the hour, `codync_mem::compaction::Idle::folds_changes`, i.e. a `warm_for` of 30 minutes or more or a `cold_after` of an hour at most, and an agent that can reopen its session or has no compact command); anywhere else it applies now, as before this plan, and a warm reopen there sends the current servers, but a tool given to a thread or group chat, whose session is [append-only](../architecture/prompt-format.md#append-only), waits until its cache is gone (`Actor::tools_wait`). Analytics: `rebase` and
   `turn_finished` `rebased`. Decided while building: Codex stays on the first-message route (moving live sessions
   onto `developerInstructions` would change where their instructions live mid-conversation; the replacing
   `<bot_profile>` carries the latest after each rebase); an agent that can't reopen a session keeps its process
   after the compaction and isn't rebased by the condition; Codync's carry replaces the `long` handoff card for an
   agent with no command. The `warm-patch` and `rebase` scenarios in `tools/agent-upstream` run in CI only, never
   on the maintainer's computers; the upstream rows for Cline's and Cortex's MCP gaps are on their pages.

Docs move with each: [context and memory](../features/context-and-memory.md), [conversation runtime](../architecture/conversation-runtime.md),
[prompt format](../architecture/prompt-format.md), [idle and prompt cache](idle-and-prompt-cache.md), [analytics
events](../reference/analytics-events.md), the upstream pages. The bot's new fields are additive, so no `minApp`.

## Decisions

Decisions of 2026-12-19:

1. **A tool given while the cache is warm: C.** Agents that defer MCP tools behind tool search take it now (the agent
   restarts into the same session before its next turn): Claude Code always, Codex when its model supports
   `tool_search`, and the others the [agent table](#every-agent) marks deferred once their `warm-patch` scenario shows
   the cache holds. Agents that load tools upfront get a warm patch, and the tool arrives at the rebase. A connection
   the bot itself requested (`request_connection`), or a tool the user turned on in answer to the bot's question in
   the same conversation, applies now on every agent. On a deferring agent that announces new tools itself (Claude
   Code appends its own notice of new deferred tools after a restart with a new `--mcp-config`, keeping the prefix),
   that notice is the warm patch: Codync sends no `connectors` warm patch for a change that only adds or removes
   tools there, so the news isn't said twice. Text changes (grants, a computer online, profile, instructions,
   settings) still go as Codync's warm patches (2026-12-20).
2. **One action, one condition** (replacing the per-agent routes and "rebuild only when cold"): the rebase is the
   agent's own compaction with the latest prompt and servers, or a fresh session with a summary where it has no
   compact command, the same for every agent. It runs at the first moment one condition holds: the bot at rest,
   something to fold (a warm patch other than memory, or a large context), and the cache about to expire or already
   gone. No separate fallback: the same check, run on every change and every message, covers a missed moment.
3. *(Dropped 2026-12-20.)* It said a rebase always rebuilds the prompt while the agent's own compaction at its limit
   is not one. Now **every compaction Codync triggers is a rebase** ([below](#every-compaction-is-a-rebase));
   since 2.65.0 one beside [running work](#at-rest) isn't.
4. **Two new per-bot settings** ([settings](#settings)): *Compact while idle* switches the rebase, on by default; the
   agents' own keep-warm pings, off by default. The user's own agent config comes first.

## Settings

Both sit next to *Summarize long chats* in the chat's model panel, on every client (iOS, Android, desktop, terminal
UI), and are kept per bot (its threads follow the bot, as with `compaction`).

### Compact while idle

- Bot field `idleCompaction` (bool, default `true`, labelled recommended): Codync rebases the bot's idle chat on the
  [condition](#the-rule). It no longer depends on the threshold: under Auto the agent still compacts on its own at its
  limit, and the rebase also runs when the context is past the idle size or a warm patch other than memory waits. Off: no idle rebase (the user's manual
  compaction and the threshold's still rebase), and the agent doesn't wait past its idle stop for one.
- **Its time and size** (`idleCompactionAfter` in minutes, `idleCompactionSize` in tokens; `null`: recommended) are the
  user's to choose, below the switch. The recommended ones are worked out from what the provider says of its cache
  ([prompt caches](../reference/prompt-caches.md)), whatever *Summarize long chats* says. How they work with the rest:
  [idle time and chat size](../features/context-and-memory.md#idle-time-and-chat-size).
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
  compacted twice ([a compaction at rest](../features/context-and-memory.md#a-compaction-at-rest)).
- **The user's own config comes first**: a value the user set for the agent's own (Claude Code's `idleCompaction`,
  oh-my-pi's `compaction.idleEnabled`, OpenCode's `experimental.idle_compaction`) is the switch's value, shown
  read-only with `idleCompactionFrom: "agent"` ("From your agent's settings"). On there, Codync runs the rebase the
  user asked for, through the agent's own command, while the agent's self-triggered one stays off.
- Not idle compaction, so left alone: CodeBuddy's compaction before the next message after an hour idle (with half its
  window in use), and Hermes' `idle_compact_after_seconds` in ACP. Both run only when a message arrives and need the context still large, which
  the rebase has already made small.
- Analytics: `bot_updated` lists `idleCompaction` in `fields` and adds `idleCompaction` (its new value, as
  `slowNearLimit` does), and so for the time and the size (the number, or `recommended`); the rebase itself is the `rebase` event ([analytics](#analytics)).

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
| OpenCode | `warming` (off) | `opencode.json(c)`, user and project, or `settings.cache.warming` of a provider or a model | nothing to do (off by default); On sets `warming: true` through `OPENCODE_CONFIG_CONTENT` | `config/warming.ts`, `plugin/warming.ts` |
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
- Analytics: `bot_updated` lists `cacheWarming` in `fields` and adds `cacheWarming` (its new value); a new
  `cache_warming_applied` at each agent start for an agent that has pings: `agent`, `state` (`off`/`on`, `unknown`:
  Droid without the user's own value), `from` (`bot`: the switch, `agent`: the user's own config, or an agent that
  keeps its own).

