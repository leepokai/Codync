---
description: Read before you change when a usage limit's rest ends, or when a bot stays on its fallback although its agent has usage again.
---
# A limit that is reset early

A login out of usage [rests](../agent-fallback.md#the-network) until the reset its limit named. Providers sometimes give
the usage back before that, and new turns pass over a resting login, so nothing else would find out (#1873). Each check
of a login's usage ([every five minutes](../usage-limits.md), and when a person refreshes Usage) looks for it as it
lands (`fallback::usage_checked`, `rest::Check`).

## When a rest ends early

One window has to be read twice:

1. **Used up** (99.5% or more) while the login rested: by the check, or by whatever was read before it, unless that
   window had reset by the time the rest began. Its id is kept (`kv` `rest_window.<the rest's key>`), so a check after a
   host restart still knows it. With several used up, it is the one that resets last.
2. **With room again** (under 90% used) in a later check, with none of the login's own windows used up.

The rest is then over at that moment, as if its time had come: the bots on that login show it, the next turn goes back
to it, and failing again within 10 minutes makes the next rest longer (`rest/flap.rs`). A model's own rest (Claude Code's
weekly Opus limit) ends the same way by that model's window, and so does a login that rested for one model's week because
no other model was left. The rest records that model family directly. Two models can reset at the same time,
and the time in a refusal can differ from the time in the usage reading or be missing.

## What doesn't end one

- **A limit no window showed used up.** The agent refused while every window it reports had room, so room says nothing
  about that limit. Ending such a rest would send every bot back to the same refusal every five minutes.
- **A reading that isn't a check.** Claude Code's status line and its rate-limit event bring some windows, and a status
  line repeats what its session last heard, which may be from before the limit.
- **A check asked before the login began to rest**, however late it lands.
- **A check that failed or doesn't have that window.** Codex's comes back empty when it fails.
- **A window from 90% to 99.5%.** One that slides (OpenCode Go's 5-hour one, added up on this computer) frees a little at
  a time, and the next turn would run into the limit again.

## A turn that waited for the limit

When every agent of a chain rested, the turn waits for the first to come back (*Resend when the limit resets*). A limit
reset early sends it at once (`resend::limit_reset`), if an agent of its chain can answer now, and its notice says when it
went out: "Resent at 3:00 PM".

## Limits

- A login whose usage only comes with its turns (a `claude setup-token` login, whose `/usage` reports no limits) isn't
  checked while it rests, so it keeps its time. So does one with no reading at all, an hour at a time.
- A rest that already outlived its limit when the host was updated to 2.68.0 keeps its time: no check saw its window used
  up. **Switch back** ends it.

## Analytics and tests

`limit_reset_early` counts each login brought back this way. `agent_returned` with `trigger: manual` and `hadRoom: true`
is the failure: the user pressed Switch back on a login that still rested for a usage limit though its last reading had
room ([events](../../reference/analytics-events.md)). The rules are tested in `host/src/agent/fallback/rest/early.rs`, a
reading that lands on a resting bot with a waiting turn in `host/src/usage/services.rs`.
