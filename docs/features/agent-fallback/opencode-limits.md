---
description: Read before you change how a bot on OpenCode moves on when its model's provider fails, or when a provider's limit, outage or missing model stops such a bot.
---
# OpenCode's providers

Part of [agent fallbacks](../agent-fallback.md#when-the-bot-moves-on-fallbackreason): one OpenCode login runs models of
many providers, so what failed is read per provider, and rests per model. The same on the ACP registry's older id for
OpenCode 2, `opencode-v2`.

OpenCode 2.x answers a failed prompt with the provider's own words as the message, in whatever language, and names what
failed beside them: `data` is `{service: "session", errorName, status, retryAfterMs}`, `status` the provider's HTTP
status. `acp::opencode_failure` turns the name into the category the other agents' adapters send:

| `errorName` | Reason |
|---|---|
| `provider.quota`; a limit of OpenCode's own plans or of a ChatGPT login: `provider.free-limit`, `go-limit`, `go-active`, `budget-limit`, `model-budget-limit`, `chatgpt-limit`, `chatgpt-workspace-limit` | `usageLimit` |
| `provider.quota` with status 402 (no credit left), `provider.go-access` (a Go subscription that ended) | `outOfCredits` |
| `provider.rate-limit` | `rateLimited` |
| `provider.internal`, `provider.timeout`; `provider.transport` (it can't be reached, while the computer is online) | `overloaded` |
| `provider.no-route`, `provider.invalid-request` with status 404 | `modelMissing` |
| none: a refused key or model is ACP's `-32000` | `providerAuth`, or `signedOut` on OpenCode's own models |

Any other name (a request too long, a filtered answer) doesn't move the bot on: the next agent would fail the same way.

- **What rests.** A limit, an empty account or an outage of another provider rests the model it was on, on that login
  (`provider_auth::on_a_providers_account`): the login's other models go on, and so do the bots on them. Zen and Go
  models (`opencode/…`, `opencode-go/…`) run on OpenCode's own account, so their limit rests the login. A fallback's row
  on every client says until when its own model rests, matched by the model's id (`rest::model_key`): `gateway/glm` at
  its limit says nothing of `gateway/glm-5`.
- **Many logins.** Each login in the list is tried once per turn, in order, and rests by itself, however many there are.
- **How long.** The times of the [table of reasons](../agent-fallback.md#when-the-bot-moves-on-fallbackreason): OpenCode
  has no usage reading per provider, so a used-up quota rests an hour at a time. `retryAfterMs` isn't read: OpenCode
  already waited for it as often as it retries.
- **What ends it sooner.** What ends a login's rest: a turn that ends normally on that model, a pick of it or Switch back
  (`fallback::end_rest`), and the network back after an outage that caused it (`rest::end_outage`). An answer on another
  model of the login leaves it resting.
- **How soon.** A quota, a refusal or a missing model is answered at once. A rate limit or an outage only after OpenCode's
  own retries, about 80 seconds (2.7.0), so a list of such logins takes that long for each.
- **Not read:** OpenCode 1.x and its fork Kilo call every error `APIError`. A bot never runs on OpenCode 1.x
  ([opencode](../../upstream-agents/opencode.md)); Kilo stops there with the provider's words.

Checked by `host/tests/opencode_limits_e2e.rs`, `apps/desktop/e2e/fallback-provider-limit.spec.ts` and
`apps/maestro/fallback-provider-limit.yaml` on stand-ins, and by the upstream check's `provider-limit` on the real one
([upstream agents](../../guides/test-stack/upstream-agents.md)). A limit whose name isn't in the table reads in
`turn_finished` as `agent_reason` `quota` or `rate_limit` ([events](../../reference/analytics-events.md)).
