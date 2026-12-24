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

## What it costs

A tenth of the agent's window and at most 20,000 tokens, once for each such session; the latest 12 messages when no
window is known. Half of that when the chat's own recap goes too: a thread that moved down the chain in the middle of
its work. A fork reads the chat's whole context, most of it from the prompt cache. `handoff_carried` counts them as
`kind: chat`.

It is told once: a compaction may drop it. A two-bot conversation opens a new session after each
[settled exchange](../conversations.md#one-history-a-new-fork-after-settlement), so there each exchange pays for it again.
