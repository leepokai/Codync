---
description: Read before you build Auto, which picks the agent for each message. Decided, not built.
---

# Auto: picking the agent for each message

**Status: decided, not built** (2026-12-14). Nothing is built; this page records the owner's idea, what research
settled and the open questions the owner settled on the recommended answers. The UI is drawn in a design the owner
is still choosing from (two versions); [UI](#ui) records the recommended one.

**Auto** lets a bot pick, for every message, which of the user's agents answers it: a small decision model is asked
whether each agent can handle the message, and the first one in the user's order that it trusts enough takes the turn.
It is a superset of [agent fallbacks](../features/agent-fallback.md): the same ordered list of steps, the same rests,
the same move to the next step when one can't answer; Auto only adds a choice before the turn starts. With the
decision model gone (timed out, failed, turned off) Auto behaves exactly like the fallback chain.

Sources of truth this builds on: [agent fallbacks](../features/agent-fallback.md) (steps, logins, rests, the
conversation's chain), [usage limits](../features/usage-limits.md) (windows, usage brakes), [login
profiles](../features/login-profiles.md), [connector credentials](../features/connector-credentials.md) (the host
vault), [secrets](../reference/secrets.md), [analytics](../features/analytics.md).

## Contents

- [Decided](#decided)
- [How a message is routed](#how-a-message-is-routed)
- [The request](#the-request)
- [What it reuses](#what-it-reuses)
- [What it adds](#what-it-adds)
- [UI](#ui)
- [Later](#later)
- [Sources](#sources)

## Decided

1. **One ordered pool, no cost tiers.** The user picks a few agents (harness + login + model + effort, the same shape
   as a fallback step) and orders them. There is no "cheap / strong" split and no tier to fill in: the order is the
   user's preference, cheapest or favourite first.
2. **No per-agent scores from the user.** No router we surveyed asks end users to rate each model; numeric scores only
   appear in operator config files or admin APIs ([sources](#sources)). What an agent is good at comes from a
   description Codync ships, plus an optional free-text note the user may add per agent.
3. **The host does no arithmetic on p.** The decision model answers each agent with a probability p that it can
   handle the message. The host only compares p to the threshold, in the user's order. Multiplying p by a capability
   score would count capability twice (it is already in the question's criteria), and taking the highest p (weighted or
   not) would override the user's order, which is the one thing the user set.
4. **Threshold and fallbacks.** Take the first agent in order, skipping resting ones, whose p ≥ the threshold (0.7 to
   start). Then:
   - none reaches it: the **last** available agent (the user put the strongest last, or accepts it as the end);
   - a question answered with `refusal`, or not answered: that agent counts as "no";
   - the decision call times out or fails: the **first** available agent (fall open, as the fallback chain would).
5. **The decision model runs on OpenRouter's decisions API**, `POST https://openrouter.ai/api/alpha/decisions`, with
   the user's own OpenRouter key. The model id is a setting, pinned to a version (thresholds are tuned per version);
   retrying on another decision model is Codync's own loop, not the provider's. One request carries one question per
   agent, so the message is paid for once and the questions are answered in parallel.
6. **The chat says why.** Every routed turn carries its reason, e.g. "Codex: Sonnet 0.55 under 0.7".
7. **The pool is the fallback list.** No second list: the Fallbacks section of the Agent card gets an **Auto**
   switch. With it on, the bot's own agent and then its fallbacks, in their order, are Auto's order of preference;
   with it off, nothing changes from today's fallbacks.
8. **No skipping near a limit in v1.** As with fallbacks, usage windows never skip an agent (extra usage can go
   past 100%); only rests (`rest.<login>`, `rest_model.<login>.<model>`) do. Skipping past a percent is
   [later](#later).
9. **Timeout 2.5 s**, then the first available agent answers (fall open).
10. **Default decision model `typesafe/jev-1.14`**, the model id a setting. Comparing it with `liquid/d1.3-ultra` on
    messages we label ourselves is [later](#later).
11. **The OpenRouter key lives in the host vault** (`market/vault.rs`), entered through the host API, one per
    computer, never stored by a client.
12. **Privacy is said before Auto turns on.** Turning Auto on the first time on a computer says plainly that each
    message (and the last two turns) goes to OpenRouter to pick an agent, and offers **Only zero-data-retention
    providers** (`provider.zdr: true`), on by default.

## How a message is routed

Example pool, in the user's order (numbers are illustrative, not measured):

| # | Agent | State |
|---|---|---|
| 1 | Claude Code · Sonnet | available |
| 2 | Codex · GPT (high effort) | available |
| 3 | Claude Code · Opus | available |

**Message 1: "fix the typo in the README title".** One request, three questions. Answers: Sonnet 0.94, Codex 0.95,
Opus 0.97. Sonnet is first and 0.94 ≥ 0.7, so Sonnet answers. Opus's higher p doesn't matter: the order wins. Chat:
"Sonnet: 0.94".

**Message 2: "move the sync layer to the new event store across the host and all three apps".** Answers: Sonnet
0.55, Codex 0.81, Opus 0.90. Sonnet fails the threshold; Codex is next and passes. Chat: "Codex: Sonnet 0.55 under
0.7". Had Codex been resting (its `rest.<login>` set), it would be skipped without a question and Opus would answer.

**Message 2 again, decision model slow.** The call passes its timeout (2.5 s, as Switchyard uses) or
returns an error. The turn goes to Sonnet, the first available agent, exactly as it would without Auto. Chat:
"Sonnet: router timed out". If Sonnet then hits its limit mid-turn, the ordinary [fallback
rules](../features/agent-fallback.md#when-the-bot-moves-on-fallbackreason) move the turn on down the pool.

**All under.** Answers 0.30, 0.42, 0.51: the last agent, Opus, answers. Chat: "Opus: none reached 0.7".

## The request

One question per available agent, type `noul` (it always returns p for "yes"; a two-option `choice` may omit its
probabilities). Question ids are not sent to the model, so the agent is named inside the question; option keys are.
The schema has no system prompt or few-shot field: guidance goes in `instructions`, the capability description in
`criteria` (field names inside are ours).

```json
{
  "model": "typesafe/jev-1.14",
  "provider": { "zdr": true },
  "state": "User message:\nmove the sync layer to the new event store across the host and all three apps\n\nRecent turns: (last 2, trimmed)",
  "questions": {
    "a1": {
      "type": "noul",
      "instructions": "Can the coding agent Claude Code on Sonnet handle this message well in one turn?",
      "criteria": {
        "true": {
          "good_at": "focused edits, small features, tests, explaining code",
          "context": "200K tokens",
          "operator_notes": "Use for quick fixes in this repo."
        },
        "false": {
          "not_for": "large refactors across many modules, long multi-step plans"
        }
      }
    },
    "a2": {
      "type": "noul",
      "instructions": "Can the coding agent Codex on GPT with high effort handle this message well in one turn?",
      "criteria": {
        "true": { "good_at": "multi-file refactors, careful reasoning about existing code", "context": "400K tokens" },
        "false": { "not_for": "visual or UI judgement from screenshots" }
      }
    },
    "a3": {
      "type": "noul",
      "instructions": "Can the coding agent Claude Code on Opus handle this message well in one turn?",
      "criteria": {
        "true": { "good_at": "architecture, cross-cutting changes, hard debugging", "context": "200K tokens" },
        "false": { "not_for": "nothing specific; slowest and most expensive" }
      }
    }
  }
}
```

The answer comes back as `answers.<id>` (for `noul`, its p for yes), or `{"type": "refusal"}` for a question the
model won't answer. Check the exact response shape against the [schema page](#sources) when building: the API is alpha.
Above about 32,000 bytes of text OpenRouter switches to a slower long-context mode, so `state` is the message plus a
trimmed recent context, never the whole conversation.

## What it reuses

| Need | Existing piece |
|---|---|
| The pool's entries | A fallback step `{backend, loginProfile, model, modelOptions}` (`fallback::login`, `fallback::step_key`); a step appears once |
| Skip a resting login | `rest.<login>` (`fallback::rest`), the computer's for every bot |
| Skip a resting model | `rest_model.<login>.<model>` (`rest::record_model`, `fallback::step_rest`) |
| First available agent (fall open) | `first_step` over the conversation's chain (`fallback::chain`) |
| Moving on when the chosen agent fails mid-turn | The fallback chain's reasons and handover (`fallback::reason`, the handover ledger), unchanged |
| Usage near a limit | Usage windows per login (`Usage::windows`) and `usage::above(hub, cfg, percent)`, which the usage brakes already use ([usage brakes](../features/usage-limits.md#usage-brakes)) |
| Telling the apps which step runs | `agentStep` on the bot, `fallback` on a work row |
| Storing the OpenRouter key | The host vault (`market/vault.rs`: OS keychain / Secret Service), as connector credentials and API key login profiles do |

## What it adds

- **Agent pool setting.** Per bot (and per thread with Thread settings, as the chain is): Auto on or off, and the
  ordered pool, which is the fallback list itself with an Auto switch ([decided](#decided)), so Auto off is today's
  behaviour and the user doesn't keep two lists. Every client: iOS, Android, desktop, TUI.
- **Built-in capability descriptions.** A table in the `codync-agent` crate (agent facts belong there), per harness +
  model family: good at, not for, context size. Aliases (`opus`, `default`) map to it, as `Family` does. Kept short:
  it goes into every request.
- **Optional note per agent.** One free-text field (up to 512 characters, as opencodex's notes for JEV), sent as
  `operator_notes` inside the criteria: evidence for the model, not an instruction.
- **Decision provider setting.** Per computer: the OpenRouter key (in the host vault, entered through the host API,
  never stored by a client), the decision model id (default pinned version), ZDR on by default. This is the user's own
  key, not a project secret, so [secrets](../reference/secrets.md) gets no row.
- **The reason in the chat.** A notice (or a field on `agentStep`) with the chosen agent, its p, and the ones skipped
  and why; every client shows it the same quiet way as the fallback notices.
- **PostHog events** (use and outcome, never content): `auto_routed {outcome: passed | none_passed | fell_open,
  position, pool_size, decision_model, latency_bucket}`, `auto_route_failed {category: timeout | http_error | refusal |
  bad_answer}`, `setting_changed {setting: auto_routing}`; a failure category also goes to the
  [Bug fixes](../features/analytics.md#fixing-a-bug) dashboard once a fix touches it.

## UI

Recommended version of the design (version A, "quiet"; the owner still picks between it and version B, which shows
the descriptions, a note field per row and a reason line under each reply):

- **Agent card**: an **Auto** switch in the Fallbacks heading, beside **+**. Off, the card is today's. On, each row
  (and the Model row of the bot's own agent) gets a `text.bubble` button, "What Auto knows", which opens a panel
  (desktop popover, phone sheet): Codync's built-in description, read-only in a well, and the user's optional note
  (up to 512 characters, saved with the form). A row with a note shows it as one caption line under it. The caption
  under the list states Auto's rule ("Auto asks, for each message, which agent can handle it and takes the first in
  order: Claude Code (Sonnet), then these. If none can, the last one answers.").
- **Why it was picked**: the model chip's tooltip (its long-press menu's first line on the phones, its accessibility
  label everywhere): "Auto picked Codex: Sonnet 0.55 under 0.7"; the model panel opens with the same status row the
  fallbacks use (`sparkles`), then each agent's p for that turn, the pick marked. No extra line in the
  conversation. A model picked by hand in the panel skips Auto for that message, as a pick heads the fallback chain.
- **Settings per computer** (desktop Settings → Computers, phones' Manage computers, the terminal's command palette):
  **Auto routing**: the OpenRouter key (last 4 characters shown, **Change**), the decision model id, **Only
  zero-data-retention providers**, and the threshold (0.7).
- **First time on**: a dialog (phones: the text-prompt card) with the privacy sentence, the key field when the
  computer has no key, and the ZDR switch; **Turn on** checks the key with OpenRouter first and stays open on an
  error.
- **Errors**: no key: the caption says "Auto is off until this computer has an OpenRouter key; messages go in
  order." with **Add key**; a rejected key (401/402): the same place in `danger`, with **Change key**, and the host
  stops calling OpenRouter until the key changes; a timeout or error: the turn falls open and only the chip and the
  panel say so ("Auto timed out (2.5 s): Sonnet, the first in order, answered").
- **Terminal**: an Auto field above Fallbacks (←→ / space), `n` edits the selected row's note, the description on the
  hint line, the reason in the chat header beside the `↪` line.
- **Threads' fallbacks** get no Auto switch at first.

## Later

- **Skip near a limit.** Skipping a pool agent past a percent needs a new rule; it can call `usage::above` but must
  decide whose percent (the bot's brake setting or its own).
- **Compare decision models.** Jev 1.14 (0.07 s, ZDR endpoint, most used) against Liquid d1.3-ultra (best Brier
  score, one provider, 66K context) on a set of messages we label ourselves; the Decision Index is not a routing
  benchmark.
- **Alpha API.** `/api/alpha/decisions` can change or go away; decision models have already been delisted. The model
  id stays a setting, any error falls open, and `auto_route_failed` is watched.
- **Session pin.** Whether a conversation stays on the picked agent for follow-ups (as Switchyard and opencodex pin
  sessions), since every switch costs a handover.
- **Tiers derived automatically.** Codync could infer Fast / Balanced / Smart per agent (editable) and fall open to
  the highest tier instead of the first agent. Only if falling open to the first agent proves wrong in practice.
- **Learning from outcomes.** Stop, a manual switch of agent, or a retry after an Auto pick as negative signals,
  adjusting per-agent notes or the threshold. Not before the basic flow has data.

## Sources

All read 2026-12-13.

- OpenRouter decisions API and schema: <https://openrouter.ai/docs/guides/features/decisions-schema>; decision models
  list: `GET https://openrouter.ai/api/v1/models?output_modalities=decisions`.
- OpenRouter routers: [Jev router](https://openrouter.ai/docs/guides/routing/routers/jev-router),
  [Auto router](https://openrouter.ai/docs/guides/routing/routers/auto-router),
  [Auto Code](https://openrouter.ai/docs/guides/routing/routers/auto-code),
  [Switchyard](https://openrouter.ai/docs/guides/routing/routers/switchyard-router),
  [router metadata](https://openrouter.ai/docs/guides/routing/routers/router-metadata),
  [model fallbacks](https://openrouter.ai/docs/guides/routing/model-fallbacks),
  [provider selection](https://openrouter.ai/docs/guides/routing/provider-selection).
- TypeSafe Jev: [choice](https://docs.typesafe.ai/primitives/choice), [confidence](https://docs.typesafe.ai/confidence),
  [models](https://docs.typesafe.ai/models).
- opencodex JEV combos (fail open to the first target, per-target notes): <https://opencodex.me/guides/combos/>.
- LiteLLM auto routing: <https://docs.litellm.ai/docs/proxy/auto_routing>.
- Other routers compared (OmniRoute, ClawRouter, vLLM Semantic Router, claude-code-router, new-api, Not Diamond,
  RouteLLM, Arch-Router): none lets end users score each model in a UI; numeric scores sit only in admin APIs or
  operator config files.
- Capability data and licences:
  - Artificial Analysis Data API: <https://artificialanalysis.ai/data-api/docs>, coding agents
    <https://artificialanalysis.ai/agents/coding-agents>. Its Data Platform Terms §2.4(c) forbid embedding the raw
    data in a product for third parties, and the free tier is internal use only. **Codync can't ship its scores
    built in** without a commercial agreement; OpenRouter's `/api/v1/models` `intelligence_index` comes from it too.
  - Epoch AI data is CC-BY and may be redistributed with attribution.
  - Terminal-Bench (model × agent leaderboard): <https://www.tbench.ai/>.
