# Kilo

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `_meta.terminal-auth` names `opencode` | `host/crates/agent/src/acp/auth.rs`: that method is left out | none | Kilo names its own CLI |
| Runs `/compact` but leaves it out of `available_commands_update` (7.8.32) | `host/crates/agent/src/compaction.rs`: `UNLISTED` sends `/compact` anyway | none, not filed: a list that hides it is Kilo's choice | Kilo lists it |
| Under the [upstream check](../guides/test-stack.md#upstream-agents), `stop-early` (a Stop sent right after the prompt) is sometimes ignored until the host's 15 s `CANCEL_GRACE` kill (7.8.32, seen 2026-12-15). The same run's other Stops (`stop-tool`, `stop-asking`, `stop-thinking`, `stop-stream`) ended in under a second | none: the host's kill ends the turn | Not reported yet: only that intermittent check failure, on two pull requests the same day | `stop-early` ends within 8 s (drop the `known` row in `tools/agent-upstream/accepted.json`) |
