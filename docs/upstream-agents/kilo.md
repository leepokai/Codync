---
description: Read when a bot on Kilo misbehaves, or before you change or drop what Codync works around in it.
---

# Kilo

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| `_meta.terminal-auth` names `opencode` | `host/crates/agent/src/acp/auth.rs`: that method is left out | none | Kilo names its own CLI |
| Runs `/compact` but leaves it out of `available_commands_update` (7.8.32) | `host/crates/agent/src/compaction.rs`: `UNLISTED` sends `/compact` anyway | none, not filed: a list that hides it is Kilo's choice | Kilo lists it |
| A Stop that reaches it just after the message stops the turn but leaves its `session/prompt` unanswered for 60 s. The cancel lands after Kilo began the turn and before it saved that turn's own reply message, so the interrupted turn hands back the previous turn's reply, and the ACP side (`packages/opencode/src/acp/event.ts`, `runUntilIdle`) waits for an update of that old message until its 60 s timer. The model is never asked and no tool runs. Another cancel doesn't end the wait, and a message sent meanwhile runs normally. Driving `kilo acp` (7.8.40) against a scripted model, with a cancel 0, 1, 5 and 20 ms after a session's second prompt: 45, 6, 0 and 1 of 60 were held; 7.8.32 and 7.8.44 do the same. Through the host, whose Stop follows the prompt at once, 19 of 20 waited for the 15 s `CANCEL_GRACE` kill | `host/crates/agent/src/acp/late_stop.rs` (`Capabilities::answers_early_stops_late`, Kilo only): a Stop before the turn's first word still goes out at once. If the prompt is unanswered a second later, the host reads `session/list`; once the session's `updatedAt` is at or after the prompt's send time, Kilo has taken the prompt, so it cancels once more (in case the first came before the turn began) and ends the turn itself, as `cancelled`. Nothing is sent once Kilo has answered, so the next message is never stopped. Such a Stop takes about 1.1 s (0 of 40 reached the kill). Without that sign (a slash command may not move `updatedAt`) the 15 s kill stays, as it does for a turn a restarted host took over, whose send time it doesn't know. `stop_forced` with `agent: kilo` counts the kills that remain | Not reported yet: an issue is drafted and waits for the maintainer | A prompt cancelled in the same instant is answered at once (`stop-early` passes with the patch off, over many runs) |
