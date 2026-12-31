---
description: Read before you change which agents a running turn passes over, or when a turn waits, fails or asks for a sign-in though an agent it failed on can answer again.
---
# An agent that comes back while the turn runs

A turn moves down its [chain](../agent-fallback.md) when an agent can't answer, and that agent rests. The rest may end
before the turn does: the user signs in to the agent or gives it a key, its limit resets, or another bot's turn on it
ends well. When the agent working on the turn then fails too, the turn goes back to the one that came back.

- **Only when the working agent fails.** It is never taken off a turn it can answer. The next agent is, as always, the
  first step from the top that isn't resting (`Actor::next_step`), so one that came back goes before one further down
  that the turn hasn't tried yet.
- **Once more, never a third time.** `Relay::tried` holds an agent once for each time the turn failed on it
  (`Actor::passed`), across a host restart too. So a turn ends, however often its agents come back.
- **Still signed out, it asks again.** Its first sign-in card is done by then, so a new one goes in the chat when it
  refuses the turn once more, also when another agent then answers (`Actor::left_signed_out`).
- **It hears what the others did meanwhile**, as after any move
  ([carrying the turn over](../agent-fallback.md#carrying-the-turn-over)), and the chat says
  "Codex → Claude Code (Switched back)".
- **Every turn does so**, also one with no message to send again (a routine's run, another bot's request) and with
  *Resend when the limit resets* off. That is why the turn itself goes back, instead of its messages going out again
  after it ended.

## When no agent is left

The turn ends, and its messages wait for a limit to reset or on a sign-in card
([every agent failed](../agent-fallback.md#carrying-the-turn-over)). That card is of the first agent the turn left
signed out, of those that still are (`Actor::forget_signed_in`): one the user signed in to meanwhile has its card done
already, and a second one would ask for a sign-in that came.

With two agents signed out, the messages wait on the first one's card alone. Signing in to the second completes its own
card and sends nothing. The first card stays open, and a thread's row names the agent it waits for.

`fallback_missed` with `cause: cameBack` counts a turn that ended though an agent it failed on could answer again: one
that came back twice ([analytics](../../reference/analytics-events.md)).
