---
description: Read before you change which words of an agent's error move a bot on, or when a bot stays on an agent whose provider was out of quota, down or without its model.
---
# An error that comes only in words

Part of [agent fallbacks](../agent-fallback.md#when-the-bot-moves-on-fallbackreason). Many adapters name no category for a
prompt that failed (OpenCode 1.x, Kilo, Hermes, Cursor and others), or one that says nothing (Claude's `unknown`, Codex's
`other`): they pass on what the model's provider said. `acp::failure_words` (`host/crates/agent`) reads those words, and
`fallback::reason::of_rpc` treats what it finds as the category of an adapter that names one.

| The words say | Reason | For example |
|---|---|---|
| Nothing left to pay with, HTTP 402 | `outOfCredits` | "Insufficient Balance", "payment required", "欠费" |
| Some credit left, too little for this request | `outOfCredits`, of the model alone | "requires more credits, or fewer max_tokens" |
| An allowance used up | `usageLimit` | "exceeded your current quota", "Monthly Limit Exhausted", "使用上限" |
| Too many requests in a moment, HTTP 429; a quota that says "Please retry in 12s", as Gemini's limits by the minute do | `rateLimited` | "Rate limit reached", "Resource has been exhausted", "速率限制" |
| The provider has no such model | `modelMissing` | "Model not found", "No endpoints found for", "模型不存在" |
| The provider is overloaded or failing, HTTP 5xx | `overloaded` | "currently experiencing high demand", "Internal Server Error", "访问量过大" |
| The provider can't be reached (while the computer is online: [the network](network.md)) | `overloaded` | "ECONNREFUSED", "fetch failed", "stream disconnected" |

- **Whole phrases only**, as providers document them or their SDKs print them; `*` in a phrase stands for one word, a
  model's name or a period. A word alone ("quota", "model") is never enough: a wrong match rests the login for an hour
  (`usageLimit`) or six (`outOfCredits`), for every bot on it, or takes the step out of the bot's list until its settings
  change (`modelMissing`).
- **Credit too small for one request rests the model, not the login** (`reason::unaffordable`), for the same six hours. An
  agent asks for as many tokens each time (Kilo for the model's limit, 32,000 at most; Hermes tries once more with what the
  credit covers, then gives up), so that model can't answer until credit is added. A cheaper one on the login still may.
- **A status counts** only where the words start with it or announce it: "status code 503", "API Error: 529".
- **A category that says something is believed** over the words beside it.
- **Words about a sign-in are never read**, whatever else they name ("Authentication failed: service unavailable"): the
  agent's sign-in card is the answer to them, and a turn that moved on would never show it.
- **Nor are words about something else**: a tool server (`mcp`), the computer's disk quota.
- **`RpcError.kind` stays what the adapter sent.** A session whose prompt failed without a category may be over
  (`acp::may_end_session`), so it is closed and opened again, also where the words are known.
- **An agent kept running since an earlier turn starts again first** when it refuses a new session in words about an
  overload or a connection, as with words nothing reads: what broke may be the agent itself
  ([a session that fails](../../architecture/conversation-runtime.md), `Actor::broke_while_kept`). A limit, no credit or
  a missing model moves the turn on at once.

An error nothing explains leaves the bot where it is, with the agent's own words in its chat. A turn of a bot with
fallbacks then sends `fallback_missed` with `cause` `unread` ([events](../../reference/analytics-events.md)); a
[job](every-place.md) sends none. Its `agent_reason` is what the looser list of the statistics
(`analytics::turns::reason_of`) makes of the words, so a wording this list lacks shows as `quota`, `rate_limit`,
`overloaded`, `network` or `model` there. Add it from the provider's documentation or a real error, with a test beside the
others in the module.

Checked on stand-ins by `host/tests/opencode_limits_e2e.rs` (words that move a bot on, and words that don't),
`host/tests/fallback_e2e.rs` (too little credit), `host/tests/turns_e2e.rs` (the kept agent) and, on the desktop,
`apps/desktop/e2e/fallback-words.spec.ts`. No phone flow has words that move a bot on.
