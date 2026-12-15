# Kilo

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `_meta.terminal-auth` names `opencode` | `host/crates/agent/src/acp/auth.rs`: that method is left out | none | Kilo names its own CLI |
| Runs `/compact` but leaves it out of `available_commands_update` (7.8.32) | `host/crates/agent/src/compaction.rs`: `UNLISTED` sends `/compact` anyway | none, not filed: a list that hides it is Kilo's choice | Kilo lists it |
| A `session/cancel` written in the same instant as the `session/prompt` it should stop (the way the host sends a Stop that comes as the turn starts) is sometimes lost: the prompt neither streams nor ends until the host kills it. Driving `kilo acp` 7.8.32 directly against a scripted model, a cancel in the same instant as a session's second prompt was lost in 6 of 8 tries (the other 2 ended the prompt with an error at once), and still in 5 of 8 with the cancel sent again every second; one 30 ms after the prompt stopped it every time (16 of 16, in about 0.3 s). The upstream check's `stop-early` scenario hits it about half the time, on Codync 2.63.0 (5 of 12) as on 2.64.0 (7 of 12) | **Not patched**: no clean patch, since a second cancel doesn't help and holding the cancel back would only guess at its timing. The host's 15 s `CANCEL_GRACE` kill ends the turn (`host/src/agent/bot/mod.rs`) and reopens the session on the next turn; `stop_forced` records it with `agent: kilo`. Users see a Stop pressed just as a message goes out take up to 15 s. `stop-early` is `known` for it in `tools/agent-upstream/accepted.json` | Not reported yet: an issue waits for the maintainer | A cancel written right after the prompt stops it (drop the `known` entry in `tools/agent-upstream/accepted.json` then) |
