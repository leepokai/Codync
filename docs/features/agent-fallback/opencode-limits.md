---
description: Read before you change how a bot on OpenCode moves on when its model's provider fails, or when a provider's limit, outage, refused key or missing model stops such a bot.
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
| `provider.internal`, `provider.timeout`; `provider.transport` (it can't be reached or doesn't answer in time, while the computer is online) | `overloaded` |
| `provider.no-route`, `provider.invalid-request` with status 404 or for an address that isn't one | `modelMissing` |
| none: a refused key or model is ACP's `-32000`; words about a sign-in | `providerAuth`, or `signedOut` on OpenCode's own models |

Any other name tells nothing, so [the provider's words](error-words.md) are read instead. A request too long or a filtered
answer isn't among them and doesn't move the bot on: the next agent would fail the same way.

- **What rests.** A limit, an empty account or an outage of another provider rests the model it was on, on that login
  (`provider_auth::on_a_providers_account`): the login's other models go on, and so do the bots on them. Zen and Go
  models (`opencode/…`, `opencode-go/…`) run on OpenCode's own account, so their limit rests the login, its other
  providers' models with it. Another model the chain has on that login gets one try first, unless Go's usage reading is
  full already ([one login, several models](../agent-fallback.md#one-login-several-models)).
- **Where it shows.** A fallback's row on every client shows its own model's rest, matched by the model's id
  (`rest::model_key`): `gateway/glm` at its limit says nothing of `gateway/glm-5`. In the model panel of a chat or thread
  the desktop (on hover) and Android name the model beside its login ("gateway/glm · Resets 3:00 PM"), and the iPhone
  says "Resets 3:00 PM" on the model's own row. There, and on the phones' rows, only a usage limit gives a time; any
  other rest says why ("Out of credits", or "Provider refused" for a refused key or model). The desktop's and the
  terminal's rows say "Resting until 3:00 PM" then. The terminal says nothing where a model is picked.
- **Many logins.** Each login in the list is tried in order and rests by itself, however many there are.
- **How long.** The times of the [table of reasons](../agent-fallback.md#when-the-bot-moves-on-fallbackreason): OpenCode
  has no usage reading per provider, so a used-up quota rests an hour at a time, or until the time its provider's words
  give as "Resets in 2h" (`refusal::resets_in_ms`; "Try again in 3 hours" isn't read). `retryAfterMs` isn't either:
  OpenCode already waited for it as often as it retries.
- **What ends it sooner.** What ends a login's rest: a turn that ends normally on that model, a pick of it or Switch back
  (`fallback::end_rest`), and the network back after an outage that caused it (`rest::end_outage`). An answer on another
  model of the login leaves it resting.
- **How soon.** A quota, a refusal or a missing model is answered at once. A rate limit, a failing provider or a refused
  connection only after OpenCode's own ten retries, about 85 seconds (measured on 2.7.0), so a list of such logins takes
  that long for each. By its source (`packages/core/src/model-retry.ts`, 2.7.0; not run) two waits are longer: a
  provider that names one (`retry-after`) gets up to 15 minutes before each retry, and one whose address doesn't resolve
  or has no route is tried for up to an hour before the bot moves on.
- **A variable only the terminal has.** No variable of the user's shell reaches an agent unless they import it
  ([login profiles](../login-profiles.md)), so a provider whose settings read `{env:MY_KEY}`, or name it in `env`, is
  asked without a key and refuses, and one whose address is `{env:MY_URL}` is never asked ("providers require a baseURL";
  "Invalid request URL" where a path follows it). `provider_auth::unset_variables` finds such a variable in the user's
  config and those of the project (from the folder the prompt ran in up: the bot's, or Codync's own for a background
  job), laid over each other as OpenCode does, OpenCode itself names one written `${MY_URL}`, and the failure names it
  and says to add it in an API key login profile. It names only
  what the model needed: none that only another model of the provider reads, and none of the key when another one went
  out. OpenCode sends the key saved with its own sign-in, else the first of the `env` list that is set, else the config's.
  Any other refusal names the model instead: the key is wrong or doesn't allow it, or a separate login lacks what
  another one saved with OpenCode's own sign-in. So does a provider OpenCode knows (`openrouter`) whose key is only in
  the variable it looks for by itself (`OPENROUTER_API_KEY`), since no config names that one.
- **A sign-in that isn't OpenCode's.** OpenCode's *Claude Agent* runs the user's own Claude Code, and answers a signed-out
  one with "Claude Code is not logged in. Run `claude auth login` in a terminal." The chat keeps those words, as any
  provider's about a sign-in: a sign-in to OpenCode, which the agent's card would open, changes nothing there.
- **Accounts OpenCode rotates by itself.** The *Claude Agent* (2.4.0 and later) takes a list of Claude Code folders as its
  `configDir`. It starts on the account that answered last and takes the next one only when that is at its limit, all in
  one turn, however many there are; at one that is signed out it stops, naming its folder, though later ones are free. It
  never spreads work: with every account free, each new chat is on the same one, in the terminal as through Codync. Codync
  moves on once the whole list is at its limit (`provider.quota`), and when it stops at a signed-out one. The list is in
  the user's `~/.config`, so a separate login has it too once the Claude Agent is connected there. No other provider of
  OpenCode's rotates; a plugin that does, written for 2.x, works on every login, as such plugins keep their accounts in
  the user's home.
- **OpenCode 1.x and its fork Kilo** call every error `APIError`, so theirs are read from
  [the provider's words](error-words.md) alone; 1.x retries a used-up quota without end. A computer with OpenCode 1.x runs
  its bots on the registry's 2.x, and on 1.x only when that doesn't start ([opencode](../../upstream-agents/opencode.md)).

Checked on stand-ins by `host/tests/opencode_limits_e2e.rs`, by `fallback-provider-limit` (limits), `provider-variable`
(a variable the login lacks) and `fallback-provider-refused` (a refused key, on the desktop a signed-out Claude Code too)
in `apps/desktop/e2e` and `apps/maestro`, and on the real one by the upstream check's `provider-limit` and `provider-auth`
([upstream agents](../../guides/test-stack/upstream-agents.md)). A limit whose name isn't in the table reads in
`turn_finished` as `agent_reason` `quota` or `rate_limit`, a refusal as `provider_auth`, or `provider_variable_unset` when it
names a variable ([events](../../reference/analytics-events.md)).
