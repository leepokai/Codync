# Cursor

Runs as `cursor-agent acp`. Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `session/load` comes back on the last model used in any session | `host/src/agent/bot/session.rs`: `select_model` again after loading. Not patched for the agent's default model: a bot (or a fallback step) on Cursor's default sends no model, so after a fallback step on another model on the same login, its session can stay on that model | none | Each session keeps its own model |
| Lists a model's options (effort, fast…) only through `cursor/list_available_models` | `host/crates/agent/src/acp/models.rs` (`catalog`) | none | Standard `configOptions` per model |
| No `session/close`, so a finished routine run's session keeps its MCP servers while the bot's own chat stays open | `host/src/agent/bot/lifecycle.rs`: `release_spent` keeps the run's session as spent, and `stop_spent` (or `release_idle` after background work) stops the agent once nothing runs or waits; the chat reopens its session with `session/load` | none | Cursor offers `session/close` (`sessionCapabilities.close`): the run's session then closes like any other agent's |
| Model variants as fixed ids (`grok-4.7[reasoning_effort=high,fast=true]`) | `host/src/agent/bot/launch.rs`, `host/src/agent/auth/agent.rs`: `_meta.parameterizedModelPicker`, saved variant ids split into options | none | Plain models are the default and no saved variant ids are left |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (cursor-agent 2026.10.22, `cursor-agent acp`; it has `list` only), and `session/fork` answers `-32601 "Method not found": session/fork`, so a thread starts from a brief. Not a defect: the capability is optional.

## Context usage and compaction

Checked on the installed cursor-agent bundle `2026.10.22-27dcf5f` (`cursor` 3.33.23, commit
`2e11a4762cfadb754c867325465bb36973a214e0`). Cursor's terminal UI internally tracks conversation tokens
(`conversationTokenUsage`, `totalUsedTokens`, `maxTokens`, prompt breakdown snapshots), but the ACP surface does not
republish them: the bundled ACP code contains the `usage_update` schema, yet no code path emits a `usage_update`, and
no session `compaction_update` or usable `compact` command is exposed. `/summarize` appears to be terminal-local UI,
not an ACP command Codync can send.

Codync therefore must not invent Cursor percentages, compaction or rollover timing. Cursor remains rollover-capable
only if a future version emits reliable per-session usage; until then the remaining limitation is upstream observability.
