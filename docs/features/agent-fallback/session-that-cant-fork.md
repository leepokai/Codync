---
description: Read when a thread, side session or group chat starts without knowing its bot's chat, or before you change what one is told or costs.
---
# A session that can't be a fork

A thread, a side session and a bot's chat in a group open as a [fork](../work.md#how-a-threads-session-begins) of their
home's session: the bot's chat, or the thread's own. The fork is of the session the home is on now, on any step of its
[chain](../agent-fallback.md), as long as both run the same agent on the same login (`Actor::runs_as`); a thread also
needs the same model.

## When it starts new

`session_started.start` says why ([event](../../reference/analytics-events.md)):

| `start` | Why |
| --- | --- |
| `unsupported` | The agent doesn't offer `sessionCapabilities.fork` ([which do](../../upstream-agents/acp-protocol.md#fork)) |
| `other_agent` | Its home's session is another agent's or login's: one of the two moved along the chain and the other didn't yet. For a thread also another model |
| `no_source` | The home has no session yet: a new bot, or right after `/new` |
| `failed` | The agent refused the fork |

## What it is told instead

The recap its home's own next agent would get (`agent/bot/fallback/home.rs`, `Change::Chat`), in a `<handoff>` ahead of
its first message, read from the home's chat as it is then:

- the last summary, the latest messages, the open plan and the ledger, with the calls of a turn that still runs there
  and that turn's last progress note;
- a `search_history` bookmark when the home is the bot's chat (a thread's side session can't read the thread's chat);
- the words that this is its own chat, which goes on elsewhere, and is its to answer from.

A group chat whose home has nothing to tell hears that (`codync_note kind="new_chat"`), so it doesn't answer as if it
knew. `session_started.knows` says which it was: `copy`, `handover` or `nothing`. Until 2.65.0 it was told nothing.

A successful fork already has the home conversation. When a fork fails, the new session gets one home recap. The original chat still owns its unfinished work. The host checks the summary, plan, progress notes and action descriptions for credentials before quoting them.

## Recovery after a restart

The host checks every message in a sent batch against the current chat and reset boundary. A missing, cancelled, queued, failed, removed or side message makes the batch ineligible for action recovery. For an eligible batch, the last input identifies the turn. Read from the first input so actions before a later joined message still count. If an intermediate message is invalid, the reminder to verify unknown outcomes survives without any action details. With both endpoints valid, an invalid intermediate message records `handoff_recovery` with `skipped` and `invalid_batch_member`. An invalid endpoint records `failed` and `unavailable`. Neither includes message content.

## What it costs

When the agent reports its window, the home recap gets a tenth of it, capped at 20,000 tokens. The host halves that
budget when the chat also needs its own recap. With no known window, each recap uses a separate budget of 4,000
estimated tokens, even when both go together. A fork reads the chat's whole context, most of it from the prompt cache. `handoff_carried` counts them as
`kind: chat`.

It is told once: a compaction may drop it. Each side of a conversation, a group's members too, opens a new session in
every [round](../conversations.md#rounds), so there each round pays for it again.
