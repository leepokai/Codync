---
description: Read when a bot on Qwen Code misbehaves, or before you change or drop what Codync works around in it.
---

# Qwen Code

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Terminal sign-in in `_meta: {type: "terminal", args}` instead of the spec's fields | `host/crates/agent/src/acp/auth.rs` reads it | none | The spec's fields |
| Ends a turn of its own that failed with the reason `cancelled`, as one that was stopped (0.34.0, 2026-12-29) | none: it ends with no failure notice ([own turns](../features/chat-messages/own-turns.md)) | none | `_qwencode/end_turn` says that it failed |
| Drops a `session/cancel` that comes between two turns towards a goal, or after it said that one begins (`_qwencode/start_turn`) and before that one's prompt runs: `cancelPendingPrompt` finds neither a prompt nor a queued goal turn, and the turn runs on (0.35.1: 4 of 40 Stops in the upstream check, 2026-12-31) | `host/src/agent/bot/after_stop.rs`: a turn that begins after a Stop is cancelled again on every tick until it ends ([after a Stop](../features/chat-messages/own-turns.md#after-a-stop)) | none | A cancel in that moment ends the turn that begins |
