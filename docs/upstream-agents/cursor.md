---
description: Read when a bot on Cursor misbehaves, or before you change or drop what Codync works around in it.
---

# Cursor

Runs as `cursor-agent acp`. Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `session/load` comes back on the last model used in any session | `host/src/agent/bot/session.rs`: `select_model` again after loading. Not patched for the agent's default model: a bot (or a fallback step) on Cursor's default sends no model, so after a fallback step on another model on the same login, its session can stay on that model | none | Each session keeps its own model |
| Lists a model's options (effort, fast…) only through `cursor/list_available_models` | `host/crates/agent/src/acp/models.rs` (`catalog`) | none | Standard `configOptions` per model |
| No `session/close`, so a finished routine run's session keeps its MCP servers while the bot's own chat stays open | `host/src/agent/bot/lifecycle.rs`: `release_spent` keeps the run's session as spent, and `stop_spent` (or `release_idle` after background work) stops the agent once nothing runs or waits; the chat reopens its session with `session/load` | none | Cursor offers `session/close` (`sessionCapabilities.close`): the run's session then closes like any other agent's |
| `cursor-agent acp` refuses a folder never trusted in Cursor's own terminal: `session/new` answers "Invalid request: Workspace Trust Required: <folder> is not trusted … start the ACP server with --trust, --yolo, or -f" (cursor-agent 2026.12.15; the [upstream check](../guides/test-stack/upstream-agents.md)'s first CI run, 2026-12-18, [run 50223469931](https://github.com/leepokai/Codync/actions/runs/50223469931), on a new `CODYNC_HOME`'s `probe` folder). A bot's new folder, a thread's worktree and the model probe are such folders | `host/crates/agent/src/trust.rs` types the refusal; a card asks the user, and only after Trust the agent starts with Cursor's own `--trust` for that folder, remembered ([folder trust](../features/folder-trust.md)). Codync's own empty probe and background folders get `--trust` without a card | Cursor's documented behavior | Never: it is Cursor's guard, kept |
| Model variants as fixed ids (`grok-4.7[reasoning_effort=high,fast=true]`) | `host/src/agent/bot/launch.rs`, `host/src/agent/auth/agent.rs`: `_meta.parameterizedModelPicker`, saved variant ids split into options | none | Plain models are the default and no saved variant ids are left |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (cursor-agent 2026.10.22, `cursor-agent acp`; it has `list` only), and `session/fork` answers `-32601 "Method not found": session/fork`, so a thread starts from a brief. Not a defect: the capability is optional.
