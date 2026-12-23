---
description: Read when Kimi Code refuses messages as busy, a Kimi `stop-early` check fails, or before you drop its patch.
---
# Kimi Code

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Since 2.11.0 (2026-12-23), a turn stopped just as it begins (within about a third of a second) now and then stays on the agent's books: the Stop works and the model is never asked, but every later message of that session is refused with "Invalid request: another turn is already in progress" (`data.code` `turn.agent_busy`). Waiting 20 seconds or another Stop doesn't clear it; a new process that reopens the session does. In CI, against a scripted model, 2.11.0 did it in 3 of 160 tries and again in a later series, and 2.10.2 in none of 80 (runs [51362904439](https://github.com/leepokai/Codync/actions/runs/51362904439), [51365133646](https://github.com/leepokai/Codync/actions/runs/51365133646), [51367042643](https://github.com/leepokai/Codync/actions/runs/51367042643)). Likely cause, read in its source and not proven: a turn taken back before it starts ends without the `turn.ended` event that clears the mark | `retry_refused_as_busy` (`host/src/agent/bot/fallback.rs`): the host starts the agent again once, reopens the session and sends the same message. Not while something the agent started still runs, which would end with it: then the message fails with Kimi's own words. Counted as `agent_retired` with `reason: prompt_refused` | Not reported yet: no matching issue found (2026-12-23), ours waits for the maintainer | `stop-early` passes some 160 times in a row on a newer version without `prompt_refused` |
