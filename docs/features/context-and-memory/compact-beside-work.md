---
description: Read when a chat or thread is compacted, or isn't, while its background work runs or it loses that work, and before you change agent/bot/in_place.rs.
---
# Compacted beside its work

A chat or thread that only waits for its own background work is compacted before its cache expires, and the work runs on (`host/src/agent/bot/in_place.rs`). A [rebase](../../plans/cold-rebase.md#the-rebase) would stop the agent and end that work.

## When

[*Compact while idle*](../context-and-memory.md#idle-time-and-chat-size) is on, its time is up, the chat is past its size, and the agent has a compact command of its own.

| | A bot's own chat | A thread |
|---|---|---|
| Waits for | Anything its agent runs apart from a turn, while none of its threads work | What its task waits on: work its agent reports (a command, a workflow, a monitor), or a process it left running. Not a server left listening |
| Looked at | On every input of [the rule](../../plans/cold-rebase.md#the-rule): a message its user comes back with waits for the summary | As time passes and as the computer wakes, never ahead of a message |
| Nothing runs | It is rebased | It isn't compacted: few finished threads are opened again |

So a five-minute cache, compacted only as a turn comes back, brings one in a thread only at a time of the user's own.

## What happens

1. The agent's command goes out with the keep-list, in the process that runs the work. The list asks for each job, its id and what to do when it ends, since Claude Code tells a compacted session of its commands and workflows again, not of its subagents.
2. It is no turn: no reply, no alert, no line when it fails. The chat, or the thread's task, reads "Summarizing the earlier conversation…".
3. What changed since the session opened stays in warm patches, for a rebase once nothing runs.
4. What ends meanwhile waits in the agent for the summary, and the turn it then begins about it answers in the compacted session. A message waits too. Both answered at once are one reply, a paragraph each.
5. No handoff card comes in a chat that waits for more than commands (`Actor::answers_later`): the answer belongs in this conversation.
6. It doesn't [tie the agent](../../architecture/agent-shim.md) to a host that stops: the next one hears its end as a compaction of the agent's own.

**One a wait.** It is noted before it starts, and only a turn, a message or a change allows the next. The loop guard (three a day) holds as well. In a chat, Stop ends it within 15 seconds and its commands go on, but Claude Code (2.1.354) ends its own workflows and subagents at any Stop, a turn's too. Stopping a thread stops all its work, as in any wait.

## Limits

- A background subagent's steps read as its thread's turn, so that thread is compacted only once the subagent is done.
- The computer isn't kept awake for a chat's work, as it is for a thread's.
- Kimi Code is left alone: it answers its command before it has compacted, and [refuses messages](../../upstream-agents/kimi-code.md) until then.
- Only Claude Code tells what runs inside its own process. Another agent's workflow or subagent isn't seen, so its idle stop still ends it.
- Until 2.65.0 a chat's agent stopped after ten idle minutes, and what ran inside it (a workflow, a subagent) was lost.

## What it saves

From one computer's logs of 25 days, at list prices: a wait past an hour rewrote the conversation, $51.52 a week. Compacted from 100K on, those waits cost $25.27, and the calls after them $34.54 less, as they carry less. From 200K: $29.82 and $27.73. A keep-warm request every 55 minutes would have cost $4.35, with no later call cheaper.

## Seeing it

- PostHog: `rebase` with `via: in_place` (`chat`, `context_tokens` folded, `jobs`, `jobs_lost`), and `thread_background` with `outcome: lost`.
- Tests: `in_place_tests.rs`, `host/tests/compaction_e2e.rs`, and on the real Claude Code `compact-beside` of the [upstream check](../../guides/test-stack/upstream-agents.md).
