---
description: Read when something still comes after the user pressed Stop (words, an approval card, a message, what a tool did, a turn of its own), or before you change what a Stop ends, drops or holds back.
---

# After Stop is pressed

Stop ends everything the bot's chat does (`Actor::stop`, `host/src/agent/bot/queue.rs`): the running turn, the messages queued behind it, the follow-ups that were due, and the question the bot left open. Its tasks go on. Each has a Stop of its own, and the one in the desktop's menu bar or tray stops them too.

The agent is told at once and has 15 s to end its turn (`CANCEL_GRACE`). Then its process is stopped. Most end in moments. Some finish a step first, and a few never answer.

## Until the turn has ended

Nothing its agent still says, asks for or calls goes anywhere (`host/src/agent/bot/after_stop.rs`). The chat stays as it was when the user stopped it:

| What comes | What happens |
| --- | --- |
| Text, a thought, a plan | It isn't shown. The reply the agent was writing stays as far as it was |
| A step the agent took by itself | It shows, since that is what it really did |
| A request for approval | It is answered `cancelled`, as ACP asks, under every permission setting: no card, and no automatic yes |
| A call of a tool of Codync's | It is refused, and the agent hears that its turn was stopped. That holds for every server a bot has (`api::bots::calls_tool`), so for messages, tasks, memory, routines, the computer, the browser, other computers and what goes through Composio, and for a tool that only reads |
| A choice card, a file, an artifact | It is refused too |
| A report of the bot's talks or work | It waits ([below](#what-waited)) |

All but the last row holds for any turn that is told to end for good: by *Send now*, a new session, a rewind, or the Stop of a workflow's run. A turn that stops only to go on, with a [new permission setting](../mode-switch.md) or after [a long silence](silent-turns.md#the-ways-out), is still the turn the user wants: only its requests for approval are turned down.

Codync can't hold back what the agent does without it: a command that already runs, its own tools where its mode doesn't ask, and the tools of MCP servers it reaches itself, the project's or a connector's.

Once the turn has ended, what the agent runs on in the background may not message the user or be allowed anything until they write again (`send_between_turns`, `answer_background`). A turn it begins by itself is [another matter](own-turns.md#after-a-stop).

## What waited

A report that waited as the user pressed Stop, or that comes until the turn has ended, begins no turn, also after a host restart. It is marked `stopped` in its record ([how a home reads it](../conversations/records.md#how-a-home-reads-it)), and so is what the stopped turn itself was reading, for a host that stops before that turn is over. Its capsule is in the chat with its dot, and the bot reads it with its next turn of any kind, most often the user's next message.

One that comes once the turn has ended wakes the chat as it always does. Its task went on because the user let it, and nothing else would tell them how it ended. After *Send now*, a new session or a rewind it wakes the chat at any time: those end the running turn, not what the chat does.

## What is counted

`stop_outlived` ([its row](../../reference/analytics-events.md)) for what was held back: `words` (once a turn), `approval`, `tool` or `report`. `stop_forced` counts the turns whose agent had to be stopped.
