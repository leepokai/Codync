# Kimi Code (kimi)

Upstream: [Kimi Code CLI](https://www.kimi.com/code/docs/en/) (the `kimi` binary speaks ACP itself). Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Reloads config and MCP servers from filesystem watchers (`KIMI_CODE_WATCH`, [on by default](https://www.kimi.com/code/docs/en/kimi-code-cli/configuration/env-vars.html)). Every bot on a machine shares `~/.kimi-code`, so any config change re-registers tools inside running sessions and corrupts their registry: newly announced tools answer "not found", tools that worked stop responding in the same session, and only a process restart cleans the table (four incidents across four bot sessions, 2026-11-12…25, one bot muted ~16 h) | `host/src/agent/bot/kimi_env.rs` sets `KIMI_CODE_WATCH=off` for `backend == "kimi"` launches (called in `host/src/agent/bot/session.rs`): tool changes reach a bot at process start, which is also how the corruption clears | Not reported yet | Kimi Code reloads MCP servers without corrupting the live registry (or scopes the watchers per session). Delete `host/src/agent/bot/kimi_env.rs` and its call in `session.rs` |
