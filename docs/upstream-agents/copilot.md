---
description: Read when a bot on GitHub Copilot CLI misbehaves, or before you change or drop what Codync works around in it.
---

# GitHub Copilot CLI

Rules: [README](README.md).

Codync runs Copilot's own ACP server (`copilot --acp`).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| A `session/cancel` that reaches it together with the `session/prompt` it should stop (written right after it, the way the host sends a Stop that comes as the turn starts) is sometimes kept but not acted on: the model's whole first answer streams out, and only then does the prompt end, as `cancelled`. Further cancels during that answer change nothing. Driving `copilot --acp` directly against a scripted model, a cancel written in the same instant as a session's second prompt was held this way in 3 of 60 tries on 1.0.125 and 1 of 60 plus 1 of 20 on 1.0.126; a cancel 5 ms or more after the prompt never was (0 of 160). The upstream check's `stop-early` scenario hits it now and then (once in CI, 2026-12-15, on 1.0.126), so one pass doesn't mean it is gone: repeated 80 times in CI on 1.0.129, 9 cancels were held ([run 50616585583](https://github.com/leepokai/Codync/actions/runs/50616585583), 2026-12-20) | **Not patched**: no clean patch, since a second cancel doesn't help and holding the cancel back a few milliseconds would only guess at its timing. The host's 15 s `CANCEL_GRACE` kill ends the turn (`host/src/agent/bot/mod.rs`) and reopens the session on the next turn; `stop_forced` records it with `agent: copilot`. Users see a Stop pressed just as a message goes out take up to 15 s. `stop-early` is `known` for it in `tools/agent-upstream/accepted.json` | Not reported yet: an issue is drafted and waits for the maintainer | A cancel written right after the prompt aborts the model's answer, in some 80 tries and not only one (drop the `known` entry in `tools/agent-upstream/accepted.json` then) |
