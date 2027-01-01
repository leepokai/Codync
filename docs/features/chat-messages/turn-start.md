---
description: Read when a bot stays on "Starting…", "Starting agent…" or "Resuming session…", when Stop doesn't free one whose agent hasn't had the message yet, or before you change what the host asks an agent ahead of a turn's prompt.
---

# A turn's start

Before a message goes out, its turn opens the conversation's session (`session/new`, or `session/load` or `session/resume` for one it goes on with) and puts it on the bot's model and options, mode and Fast mode. Each is a request the agent answers when it likes: ACP lets it ask the user something first, and nothing makes it answer at all. So the start listens while it waits (`host/src/agent/bot/opening.rs`), to the agent and to whatever ends a running turn. Until 2.68.0 it did neither, and an agent that asked before a switch of model held its bot for days ([#1844](https://github.com/leepokai/Codync/issues/1844)).

## What the agent asks first

Its `session/request_permission` is an [approval card](approval-cards.md) as in a running turn: the bot reads as needing the user, who is alerted. *Approve automatically* answers it where it answers that agent's other requests, and Codync never does otherwise. The one agent known to ask here is Hermes, before a switch of model ([Hermes](../../upstream-agents/hermes.md)).

- **Allowed**, the agent switches and the message goes out.
- **Turned down** (or dismissed), the conversation goes on with the model it was on. A line in the chat says so and how to stop being asked (`Picked::Kept`): the bot's model stays as the user set it, so the agent asks again the next time it opens that conversation.
- **Turned down after the [fallback chain](../agent-fallback.md) moved the bot** to another model of the same agent: the message goes out in a new session on that model, as when the agent can't switch.
- **What it asks while it loads a conversation** is that conversation's past: refused, with no card.
- **A question of its own** (an elicitation) is declined, as with no turn running: only a request for permission can wait on a card here.

## How long it may take

Each request has three minutes (`SESSION_TIMEOUT`). Then the agent is stopped, and the turn moves on along the fallback chain or fails. The clock stands still while a card waits, and starts over once the card is answered. The time limit of a routine's run or a workflow's step goes on meanwhile, and takes the card with it.

## What cuts it short

A start ends at once for what ends a running turn: Stop (the page's own for a side's turn there, the workflow step's or its run's for a step), a new session, a rewind in the bot's own chat, and the host's own stop. Any other command keeps its place in the actor's inbox (`host/src/agent/bot/inbox.rs`) until the start is over, *Send now* and a change of settings too.

An agent that still owed an answer then is stopped if it can open its sessions again, so what held it up goes with it, and so does a session it might still open. One that can't keeps running, since a stop would lose every conversation it has; a session it still opens stays in its process until that next stops.

## Across a host restart

The record of the running turn (`kv` `fallback.tried.<bot>`) says whether its prompt went out to any agent (`unsent`). One whose prompt hadn't starts again as it was, however long the host was off, as a queued message does: the same messages, or the same follow-up, with the handoff and the note on a thread's worktree it carried. An agent that had asked something asks again, on a new card. One an agent has heard is resumed or dropped as [any cut-off turn](../context-and-memory.md#turns) is.

A side's turn on a page isn't marked: its [round](../conversations.md#rounds) asks again what hadn't started. Nor is a workflow's step, which its run queues again or ends as interrupted (`host/src/workflows/service.rs`), or a call's opening, since the call is over.

## Jobs with a throwaway agent

A background job (naming, summaries, dreaming) and a side question (`host/src/chat/oneshot.rs`) have the same three minutes for each request, their prompt too. What a side question's agent asks is a side card, and a switch of model turned down ends the question, which says so. A background job asks nobody, so the request is refused.

## What is counted

`session_start_stalled` ([its row](../../reference/analytics-events.md)) for each request of a start that asked the user something, ran out of time, or was cut short after ten seconds. Its `outcome` `timeout` is on the *Bug fixes* dashboard: an agent that still never answers.
