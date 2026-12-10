# oh-my-pi

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: Codync's MCP tools aren't in the model's tool list by name. omp 18 mounts them as `xd://` devices (`xd://mcp__memory_read_memory`, called by `write` with JSON arguments as `content`; `tools.xdev`, on by default, seen on 18.14.0); omp 19 lists them in `eval`'s description as session tools a cell calls (`await tool.mcp__memory_read_memory({...})`, seen on 19.4.9, 2026-12-08) | none: the upstream check's `mcp` scenario calls `read_memory` through either path (`mcpCall` in `tools/agent-upstream/model.mjs`); the host leaves the user's `tools.xdev` alone | none: its design | Keep while omp keeps MCP tools out of the model's tool list |
| Where it never ran, each `omp acp` process creates its settings database (`~/.omp/agent/agent.db`) as it starts, before `initialize`, by check-then-create, so two started at once (a bot's start and its sign-in or model check) can crash one with `SQLiteError: … table settings already exists` and the bot fails with "Couldn't start the agent" (seen on 18.14.0) | Until that file exists, omp's starts take turns, each from before its spawn until its session request is answered (`host/crates/agent/src/acp/first_session.rs`); a start that still loses it is counted as `turn_finished` `error` `start_race` | none: not filed from this change (filing it under the maintainer's account is left to the maintainer); no upstream issue found on 2026-11-30 | omp creates its schema idempotently (`CREATE TABLE IF NOT EXISTS` or a lock) |
| Tool call titles are prose ("Creating probe bot"), not the tool's name, so Codync's own calls aren't recognized as its bookkeeping | **Not patched** (`host/src/agent/bot/tool_entry.rs` matches names only) | none | Titles or `_meta` carry the tool's name |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). omp 18.14.0 (`omp acp`, model `deepseek/deepseek-v4-pro`) advertises `sessionCapabilities.fork: {}`, which the host reads (`host/crates/agent/src/acp/capabilities.rs`). `session/fork` from a second process, right after the first one's turn and while it still held the session, returned a new session that knew the chat; the original never saw what the fork was told after. No history is replayed. The fork's first turn read 12,416 of 12,482 input tokens from the cache.
