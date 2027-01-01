---
description: Read when a turn stays on "Working" and nothing comes from its agent, when a card says that an agent has sent nothing for some minutes, or before you change how long an agent may be silent.
---

# A turn whose agent says nothing

An agent whose provider is down, or that hangs, may neither answer nor fail, and ACP has no sign of life: from outside, its turn looks like one that thinks. Until 2.68.0 it stayed on "Working" for ever, and every message, follow-up and routine of that chat waited behind it ([#1793](https://github.com/leepokai/Codync/issues/1793)).

What an agent does report ends the turn: an error, which the [fallback chain](../agent-fallback.md) may answer also where [only its words say what failed](../agent-fallback/error-words.md), or its exit. **Silence alone never ends a turn.** No limit fits every agent, and one that stops work under way costs more than a wait. So a card says how long nothing has come and offers the ways out (`host/src/agent/bot/silence.rs`).

```
prompt sent ── nothing comes ──► 15 min (60 while a call is open) ──► the card
                                   ├─ the agent says something ─► the card goes, the turn went on all along
                                   ├─ Keep waiting ─────────────► another card once it has been silent twice as long
                                   ├─ Restart <agent> ──────────► a new process goes on with the turn
                                   └─ Go on with <next agent> ──► the chain's next agent takes the turn over
```

## How long

- **15 minutes** (`QUIET`), and **60** while a call the agent made is still open: a build may print nothing for long.
- **What breaks a silence**: words, thoughts, a call or its progress, a plan, a compaction, a request to the model. What the agent used, its options and its commands don't: one that hangs may go on sending those.
- **It doesn't count** while the turn waits for something else: an approval, a question, a card of Codync's, a compaction, a Stop. It starts again after the computer slept.
- An agent that went on by itself, or that the user kept waiting for, may be silent for twice as long before the next card of that turn.

Measured on one computer in December 2026, where most agents were Claude Code's and none ran a slow model of the user's own:

| | Turns or calls | Longest while it worked |
|---|---|---|
| Silence with no call open | 5,700 turns, 99,000 gaps | 8.3 minutes; 99.9% under 5.3 minutes |
| One call of a tool | 145,745 calls | 99.9% under 20 minutes; 42 took an hour or more |

## The ways out

The card is a [choice card](approval-cards.md) that only a press answers. The bot stays on "Working", as its agent may be.

- **Keep waiting** leaves the agent to it.
- **Restart** stops the turn as Stop does (an agent that ignores it is ended after 15 seconds) and starts a new process, while the turn stays open in the chat (`go_on.rs`, shared with [*Stop and apply now*](../mode-switch.md#stop-and-apply-now)). An agent that had done nothing yet gets the message again. One that had is told to go on where it was, in its session; when it can't open that again, a new session gets the message with what was done.
- **Go on with** the next agent is there only when the chain has one that can take the turn. It moves on as after any failure, with what the first one did (reason `silent`), whose login rests for 5 minutes. This turn [doesn't go back to it](../agent-fallback/agent-that-came-back.md). When the computer turns out to be offline, the turn waits for [the network](../agent-fallback/network.md) instead.

A message the user queued meanwhile follows once the turn is over. Stop, or an end of the turn, takes the card down. A host that restarts resumes the turn, and its silence counts anew.

## Where no card comes

- **A task of the bot's**: the [watchdog](../work.md#watchdog) has the bot look at it. A thread the user started has the card.
- **A routine's run, a workflow's step**: each has a time limit of its own.
- **A conversation's page, a group**: the bot's chat isn't held up by those.
- **A turn the agent began by itself**, and a compaction.

The card sends no notification.

## What is counted

`turn_went_silent` ([its row](../../reference/analytics-events.md)) once per card, with how it ended. A turn moved on ends as `turn_finished` with `error` `went_silent`, and an agent started again as `agent_retired` with `reason` `went_silent`.
