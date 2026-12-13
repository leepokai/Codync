# Kilo

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `_meta.terminal-auth` names `opencode` | `host/crates/agent/src/acp/auth.rs`: that method is left out | none | Kilo names its own CLI |
| Runs `/compact` but leaves it out of `available_commands_update` (7.8.32) | `host/crates/agent/src/compaction.rs`: `UNLISTED` sends `/compact` anyway | none, not filed: a list that hides it is Kilo's choice | Kilo lists it |
