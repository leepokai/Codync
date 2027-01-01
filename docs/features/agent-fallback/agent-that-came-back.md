---
description: Read before you change which agents a running turn passes over, or when a turn waits, fails or asks for a sign-in though an agent it failed on can answer again.
---
# An agent that comes back while the turn runs

A turn moves down its [chain](../agent-fallback.md) when an agent can't answer, and that agent rests. The rest may end
before the turn does: its time is up (its limit reset, a minute passed since an overload), the user signs in to the
agent, gives it a key or presses **Switch back** (which ends the head's rest), or another bot's turn on it ends well.
When the agent working on the turn then fails too, the turn goes back to the one that came back.

- **Only when the working agent fails.** It is never taken off a turn it can answer, nor off one whose messages go out
  to it again (`Relay::stays`): the user had it [started again](../chat-messages/silent-turns.md#the-ways-out), say, or
  picked another mode. The next agent is, as always, the first step from the top that isn't resting
  (`Actor::next_step`), so one that came back goes before one further down that the turn hasn't tried yet.
- **Once more, never a third time.** `Relay::tried` holds an agent (its login, or one model on it) once for each time
  the turn failed on it (`Actor::passed`), across a host restart too. So a turn ends, however often its agents come back.
- **One that never rested doesn't come back.** An agent that can't run its step as set up (no such model, option or
  mode) is passed over through `Relay::skipped`. A host restart forgets that list, so the turn it cut off may ask such
  an agent once more.
- **Nor does one the user gave up on**: they moved the turn on from its card, as
  [nothing had come from it](../chat-messages/silent-turns.md) (`Relay::given_up`, which a restart forgets too).
- **Still signed out, it asks again.** Its first sign-in card is done by then, so a new one goes in the chat when it
  refuses the turn once more, also when another agent then answers (`Actor::left_signed_out`). A fallback that was signed
  out too leaves a card of its own, which holds nothing and [goes once an agent above that fallback
  answers](../marketplace/sign-in-cards.md#who-needs-the-sign-in).
- **It hears what the others did meanwhile**, as after any move
  ([carrying the turn over](../agent-fallback.md#carrying-the-turn-over)), and the chat shows a way back up the chain
  as ever: "Codex → Claude Code (Switched back)".
- **Every turn does so**, also one with no message to send again (a routine's run, another bot's request) and with
  *Resend when the limit resets* off. That is why the turn itself goes back, instead of its messages going out again
  after it ended. A job (a bot's name, a call's title, dreaming, `/side`) doesn't: [it asks each agent
  once](every-place.md).

## When no agent is left

The turn ends, and its messages wait for a limit to reset or on a sign-in card
([every agent failed](../agent-fallback.md#carrying-the-turn-over)). That card is of the first agent the turn left
signed out, of those that still are (`Actor::forget_signed_in`): one the user signed in to meanwhile has its card done
already, and a second one would ask for a sign-in that came.

With two agents signed out, the messages wait on the first one's card alone. Signing in to the second completes its own
card and sends nothing. The first card stays open, and a thread's row names the agent it waits for.

## Analytics and tests

The way back counts as `agent_fell_back` (the agent that just failed) and, up the chain, as `agent_returned` with
`trigger: auto`. `fallback_missed` with `cause: cameBack` counts a turn that ended though an agent it failed on could
answer again: one that came back twice ([events](../../reference/analytics-events.md)).

Checked on stand-ins by `host/tests/fallback_resend_e2e.rs`, `host/tests/work_e2e.rs` (a thread's task) and, on the
desktop, `apps/desktop/e2e/fallback-came-back.spec.ts`. No phone flow walks it. A limit that reset meanwhile, and the
end after a second failure, are checked by the host's tests alone.
