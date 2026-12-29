---
description: Read when a bot on Qwen Code misbehaves, or before you change or drop what Codync works around in it.
---

# Qwen Code

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Terminal sign-in in `_meta: {type: "terminal", args}` instead of the spec's fields | `host/crates/agent/src/acp/auth.rs` reads it | none | The spec's fields |
| Ends a turn of its own that failed with the reason `cancelled`, as one that was stopped (0.34.0, 2026-12-29) | none: it ends with no failure notice ([own turns](../features/chat-messages/own-turns.md)) | none | `_qwencode/end_turn` says that it failed |
