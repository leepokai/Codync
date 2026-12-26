---
description: Read when adding or checking the opt-in dashboard for observed local agent/model token usage (Codex, Pi, Claude Code).
---

# Local agent and model token usage

A separate view on the Usage page for **observed tokens** from local CLI sessions, whether Codync started them or
they were launched directly. It complements [usage limits](usage-limits.md) (subscription plan/quota windows) and
never feeds the usage brakes, header rings, fallback rests or throttling.

## Privacy and opt-in

- **Off by default, one switch per agent** (Codex, Pi, Claude Code) on the Usage page. Only the host reads the
  local metadata; the choice lives in its kv as `usage.localTokens.<agent>`.
- Adapters read **only** token counts, timestamps, and opaque model/provider/session identifiers. Prompts, chat
  content, file paths, credentials and API keys are never read, logged or sent. No model turn is started.
- Only aggregate numbers go on the wire (`usage.localTokens`), to the same authenticated paired clients that
  already receive `usage`. Sandboxed bot tokens and unpaired callers cannot call `setLocalTokensOptIn`.
- The ledger is in memory only, so a host restart starts again from the files; no raw event log is persisted.

## Sources

| Agent | Local metadata | Dedup / accounting |
| --- | --- | --- |
| Codex | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl[.zst]` | `payload.usage` per response, keyed by `response_id`; `turn_token_usage` and `thread_token_usage` are cumulative and ignored. `cached_input_tokens` and `reasoning_output_tokens` are subsets of `input_tokens`/`output_tokens`. Model comes from `turn_context.model`. Compressed `.zst` files are decoded through the local `zstd` CLI when installed and skipped otherwise. |
| Pi | `~/.pi/agent/sessions/**/*.jsonl` | `usage` rows keyed by `id`; `cached_input` = `cacheRead + cacheWrite`; `cost.total` is Pi's own reported cost, never a price estimate. `model_change` tracks a model switch mid-session. |
| Claude Code | `~/.claude/projects/**/*.jsonl` | `assistant` rows with `message.usage`, keyed by `uuid`; `cached_input` = `cache_read_input_tokens + cache_creation_input_tokens`, both already counted within `input_tokens`. `message.model` / `requestedModel` name the actual model. |

Adding another agent is one implementation of `codync_agent::usage::local_tokens::Adapter` plus a row in
`local_tokens::adapters()`.

## Aggregation and display

- Incremental reads start after each agent's last seen timestamp; events are keyed by a stable id so repeated,
  cumulative or imported entries never double count. A 60-second per-agent throttle bounds repeated requests.
- Missing files, partial writes, corrupt compression, unsupported schemas and huge files fail closed: skipped
  files are counted in `agents[].skippedFiles`, and an agent with nothing readable reports `unavailable` or
  `corrupt` rather than a guessed zero.
- The Usage page shows a combined summary (when unfiltered) and a per agent / provider / model breakdown, with
  input, cached input, output, total, requests, session count and reported cost. Unknown fields display as `—`.
- Filters: today, last 7 days, last 30 days or a custom date range, plus agent and model dropdowns. The host
  applies the filter before returning aggregates; timestamps are UTC instants from the records, so different
  time zones agree on the window.
- **Cost is never estimated.** Only Pi's own reported cost is shown, and only when every row in the sum reported
  one in the same currency; otherwise cost is absent.

## Compatibility and limits

- `usage.localTokens` is additive to the `usage` event, `hello` and the `usage` API answer; older clients ignore
  it, and older hosts omit it (the desktop section then stays hidden). No `minApp` bump is needed.
- iPhone, Android and the terminal UI keep showing plan limits and ignore the additive field; the detailed
  token breakdown is desktop-only in this change.
- Only the three adapters above are supported; other agents' local logs are not read.
