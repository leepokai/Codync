---
description: Read when you ask how one agent compacts, takes MCP servers on a reopen or tells its cache time, as researched in December 2026.
---
# Every agent, as researched

Not kept up to date: what holds for an agent now is on its [upstream page](../../upstream-agents/README.md) and in [prompt caches](../../reference/prompt-caches.md).

Researched 2026-12-19 from each agent's official docs, its source at the default branch where it is public, and
else its published package or binary read as text (the weakest source, marked as such). No agent was installed or
run on this computer; *unverified* marks what no source states. The table keeps only what the rebase needs:
*Rebase* is the agent's compact command (found at run time from the commands it lists,
`codync_agent::compaction::command`; the column says what the research found), or *fresh* (a new session seeded with a
summary). *Servers* is whether a reopen in a new process takes Codync's `mcpServers`. *TTL* is how the host learns it
([live TTL](live-ttl.md)); what each provider states of its cache, with its words and the day they were read, is in
[prompt caches](../../reference/prompt-caches.md) and corrected this column on 2026-12-22.

| Agent | Rebase | Servers on reopen | TTL | Sources |
|---|---|---|---|---|
| Claude Code | `/compact` (native adapter); then Claude Code switches to the current system prompt | yes (`--mcp-config` each launch; servers added later come as deferred tools) | **exact**: `result.usage.cache_creation.ephemeral_5m/1h_input_tokens` (main loop only; subagents in `modelUsage`); `isUsingOverage` in the rate-limit event | [CLI reference](https://code.claude.com/docs/en/cli-reference), [prompt caching](https://code.claude.com/docs/en/prompt-caching), [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking); `native/claude/launch.rs`, `session.rs` |
| Codex | `thread/compact/start` (native adapter) | yes (`config` `mcp_servers.*`) | no TTL field; server default (≥30 min on GPT-5.6+, Codex sends no `prompt_cache_ttl`); usage has `cachedInputTokens` and `cacheWriteInputTokens` (Codync drops the write) | openai/codex `ThreadResumeParams.ts`, `core/src/session/mod.rs`, `client.rs`, `spec_plan.rs` |
| Cursor | fresh | sent; honoured on load unverified | unknown, and no usage events at all: bound | [cursor](../../upstream-agents/cursor.md); forum.cursor.com |
| GitHub Copilot | `/compact` | yes ("provide MCP servers when starting or loading sessions") | **exact** after a write whose provider names the time: its `assistant.usage` event, sent over ACP to a client that asks (`cachePolicyTtlSeconds`, `cacheExpiresAt`); it picks Claude's time per call; its answer's cached read/write count the session so far. Else observed from the event's first call (Gemini: bound, 24 h) | github/copilot-cli `changelog.md`; github/copilot-sdk docs |
| Gemini CLI | fresh | yes, merged over settings | Gemini implicit, best effort up to 24 h: bound | gemini-cli `acpSessionManager.ts`, `core/src/core/client.ts`; [caching](https://ai.google.dev/gemini-api/docs/caching) |
| Google Antigravity | `/compact` where it lists it, else fresh | unverified | no page states one, and it offers Claude too: observed | [antigravity](../../upstream-agents/antigravity.md); antigravity.google CLI docs |
| Qwen Code | `/compress` | yes (new process) | with a key `cache_control` 5 min, 1 h with `cacheRetention` for Claude and `qwen4*`; none on its subscription; read tokens only | qwen-code `acpAgent.ts`, `core/client.ts`, `dashscope.ts` |
| Kimi Code | `/compact` | yes (new process; a fork ignores them) | Kimi's API 5 min; its own sign-in states none: observed; no cache fields over ACP | MoonshotAI/kimi-code `server.ts`, `profileService.ts`; [context caching](https://platform.kimi.ai/docs/guide/context-caching) |
| Kilo | `/compact` (unlisted) | in a new process (adds only inside one) | ephemeral 5 min; read and write reported | Kilo-Org/kilocode `acp/service.ts`, `session/prompt.ts`, `instruction.ts`, `transform.ts` |
| Cline | fresh | **no**: ACP `mcpServers` are ignored altogether, a gap today too ([cline](../../upstream-agents/cline.md)) | 5 min on Anthropic routes; no usage over ACP: bound | cline `apps/cli/src/acp/acpAgent.ts`, `session-updates.ts` |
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
| CodeBuddy Code | `/compact` | yes | 1 h on its Claude models, unless `CODEBUDDY_DISABLE_PROMPT_CACHING_1H=1`; read and write reported | `codebuddy` 2.191.3 bundle and its docs; [codebuddy-workbuddy](../../upstream-agents/codebuddy-workbuddy.md) |
| WorkBuddy | `/compact` | yes | as CodeBuddy | `codebuddy-lite-wb.mjs` (not the app itself) |
| MiniMax Code | `/compact` | yes, explicitly replaced | assumes 1 h for long retention, 5 min on Messages routes with a key of one's own; read and write reported: observed | `mcode` 0.8.9 bundle |
| Junie | fresh | unverified | default model on OpenAI with `prompt_cache_retention: 24h`; Anthropic 5 min (neither in its docs): observed; read and write reported | Junie 4327.8 release |
| Cortex Code | `/compact` | **no**: ignores `mcpServers` on new, load and resume, so Codync's servers never reach it (a gap today, now on [its page](../../upstream-agents/cortex-code.md)) | server-side, unknown; read and write reported: observed | `cortex` 1.2.70 binary strings |
| Poolside | `/compact` | unverified | requests no caching (estimates its provider's TTL from misses); read and write reported: observed | poolsideai/pool README and CHANGELOG, `pool` 1.0.16 strings |
| Doubao | `/compact` (its compact starts a new context section seeded with an excerpt) | yes (`openMcp`) | server-side, invisible; no usage sent: bound | installed `doubao` 2.39.1 runtime |

Cline and Cortex Code take no MCP servers from Codync at all, a gap of their own that a rebase can't close
([cline](../../upstream-agents/cline.md), [cortex-code](../../upstream-agents/cortex-code.md)). An agent whose `rebase`
scenario fails stays on warm patches only until it is fixed, with a `known` entry naming its upstream row.

Agents that keep their cache warm by themselves while a bot is idle, on the user's tokens: pi (`cacheWarming: idle`
by default) and oh-my-pi (`providers.cacheWarming: idle`), both for a few providers and large contexts only, Hermes (up
to 3 keep-alives per message; none on Responses API routes, nor on unpriced and subscription ones), Devin (a background
cache refresh), and Droid when set to `5m-1h-keepalive`. OpenCode's are off by default. The idle plan rejects
keep-warm pings ([option 5](../../plans/idle-and-prompt-cache.md#options)): [decision 4](../cold-rebase.md#decided).
