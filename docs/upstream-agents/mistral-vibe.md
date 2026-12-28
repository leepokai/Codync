---
description: Read when a bot on Mistral Vibe misbehaves, or before you change or drop what Codync works around in it.
---

# Mistral Vibe

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| An exhausted Vibe allowance names no error category: it comes as the bare message "Vibe budget exhausted.", or as code `-31001` (also used for plain rate limits) with `data.reason: "usage_limit"`, so the bot's fallback didn't take over (#742) | `host/crates/agent/src/acp.rs` (`vibe_kind`): either shape gets the kind `usage_limit_exceeded`, which the host's fallback treats as a usage limit | none: Vibe's own error shape, not a bug to report | Vibe sends a standard category (`data.errorKind`) |
