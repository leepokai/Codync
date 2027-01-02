---
description: Read when a turn stays on "Working" and nothing comes from its agent, when a card says that an agent has sent nothing for some minutes, or before you change how long an agent may be silent.
---

# A turn whose agent says nothing

An agent whose provider is down, or that hangs, may neither answer nor fail, and ACP has no sign of life: from outside, its turn looks like one that thinks. Until 2.68.0 it stayed on "Working" for ever, and every message, follow-up and routine of that chat waited behind it ([#1793](https://github.com/leepokai/Codync/issues/1793)).

What an agent does report ends the turn: an error, which the [fallback chain](../agent-fallback.md) may answer also where [only its words say what failed](../agent-fallback/error-words.md), or its exit. **Silence alone never ends a turn.** No limit fits every agent, and one that stops work under way costs more than a wait. So a card says how long nothing has come and offers the ways out (`host/src/agent/bot/silence.rs`).

```
prompt sent ── nothing comes ──► 15 min (60 while a tool call is open) ──► the card
                                   ├─ the agent says something ─► the card goes, the turn went on all along
                                   ├─ Keep waiting ─────────────► another card once it has been silent twice as long
                                   ├─ Restart <agent> ──────────► a new process goes on with the turn
                                   └─ Go on with <next agent> ──► the chain's next agent takes the turn over
```

## How long

- **15 minutes** (`QUIET`), and **60** while a tool call of the turn is still open: a build may print nothing for long. `CODYNC_SILENT_TURN_SECS` sets the 15 minutes, in seconds, for a test; an open tool call then has four times as long too.
- **What breaks a silence**: words, thoughts, a tool call or its progress, a plan, a compaction, a request to the model. What the agent used, its options and its commands don't: one that hangs may go on sending those.
- **It doesn't count** while the turn waits for something else: an approval, a question, a card of Codync's, a compaction, a Stop. It starts again after the computer slept.
- An agent that went on by itself, or that the user kept waiting for, may be silent for twice as long before the next card of that turn.

Measured on one computer in December 2026, where most agents were Claude Code's and none ran a slow model of the user's own:

| | Turns or tool calls | Longest while it worked |
|---|---|---|
| Silence with no tool call open | 5,700 turns, 99,000 gaps | 8.3 minutes; 99.9% under 5.3 minutes |
| One tool call | 145,745 calls | 99.9% under 20 minutes; 42 took an hour or more |

## The ways out

The card is a [choice card](../chat-messages.md#choice-cards) that only a press answers. The bot stays on "Working", as its agent may be. As any [card that waits on the user](../../design/notification-dots.md#cards-that-wait-on-you), it turns the chat's dot amber and a Live Activity to *Needs you*, and opens the desktop's [notch island](../notch-island.md) where that is on. No notification goes out.

On a [call](../voice-call.md#how-the-voice-talks) the voice says it as any choice card. **Limit**: for a thread's card, a realtime voice is told that a message in the thread answers it too, and this card takes only the press (`relayed_choice` in `host/src/chat/calls/announce.rs`; read in the code, not walked).

- **Keep waiting** leaves the agent to it.
- **Restart** stops the turn as Stop does (an agent that ignores it is ended after 15 seconds) and starts a new process, while the turn stays open in the chat (`go_on.rs`, shared with [*Stop and apply now*](../mode-switch.md#stop-and-apply-now)). An agent that had done nothing yet gets the message again. One that had is told to go on where it was, in its session; when it can't open that again, a new session gets the message with what was done. Either way the turn stays on the agent the button names (`Relay::stays`), also when that one stood in for an agent that can answer again by then: *Go on with* offers that one.
- **Go on with** the next agent is there only when the chain has one that can take the turn. It moves on as after any failure, with what the first one did (reason `silent`). Its login rests for 5 minutes, or on [OpenCode's other providers](../agent-fallback.md#one-login-several-models) that model alone. This turn [doesn't go back to it](../agent-fallback/agent-that-came-back.md). When the computer turns out to be offline, the turn waits for [the network](../agent-fallback/network.md) instead.

A message the user queued meanwhile follows once the turn is over. One that had joined the turn (*Send now*) reaches an agent once, whichever way the user takes. Stop, or an end of the turn, takes the card down. A host that restarts resumes the turn: the card expires, and the silence counts anew.

## Where no card comes

- **A task of the bot's**: the [watchdog](../work.md#watchdog) has the bot look at it. A thread the user started has the card, in its bot's chat and on its own page as every card of a thread; its own row goes on as working, with no amber dot. So has one an [outside app](../mcp-access.md) started, and that app may press it too (`thread_pending`).
- **A routine's run, a workflow's step**: each has a time limit of its own.
- **A conversation's page, a group**: the bot's chat isn't held up by those.
- **A turn the agent began by itself**, and a compaction.

## What is counted

`turn_went_silent` ([its row](../../reference/analytics-events.md)) once per card, with how it ended; a card that a host restart ends sends `decision_expired` (`restart`) instead. A turn moved on ends as `turn_finished` with `error` `went_silent`, and an agent started again as `agent_retired` with `reason` `went_silent`.

Checked on stand-ins by `host/tests/silent_turn_e2e.rs` (the ways out) and `host/src/agent/bot/silence/tests.rs` (when the card comes, how it ends and which agent goes on). Walked by hand on the desktop and on the iPhone simulator on 2027-01-02, in the terminal UI on 2027-01-01. Unverified on Android and over a real sleep of the computer, and no app's own tests bring the card up.
