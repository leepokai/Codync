---
description: Read when a chat or thread is compacted, or isn't, while its background work runs or it loses that work, and before you change agent/bot/in_place.rs.
---
# Compacted beside its work

A chat or thread that only waits for its own background work is compacted before its cache expires, and the work runs on (`host/src/agent/bot/in_place.rs`). A [rebase](../../architecture/agent-prompt-and-cache.md#6-the-rebase) would stop the agent and end that work.

## When

[*Compact while idle*](../context-and-memory.md#idle-time-and-chat-size) is on, its time is up, the chat is past its size (by the recommended one, a chat compacted before needs 100K more than that left), and the agent has a compact command.

| | A bot's own chat | A thread |
|---|---|---|
| Waits for | Anything its agent runs apart from a turn, while none of its threads work | What its task waits on: work its agent reports (a command, a workflow, a monitor), or a process any other agent left running (never on Windows). Not a server left listening |
| Looked at | On every input of [the rule](../../architecture/agent-prompt-and-cache.md#7-when-the-rebase-runs-one-condition): a message its user comes back with waits for the summary | As time passes and as the computer wakes, never ahead of a message |
| Nothing runs | It is rebased | It isn't compacted: few finished threads are opened again |

So a five-minute cache, compacted only as a turn comes back, brings one in a thread only at a time of the user's own.

## What happens

1. The agent's command goes out in the process that runs the work, on Claude Code with the keep-list. Codex has that in its config, any other agent in its opening. The list asks for each job, its id and what to do when it ends, since Claude Code tells a compacted session of its commands and workflows again, not of its subagents.
2. It is no turn: no reply, no alert, no line when it fails. The chat, or the thread's task, reads "Summarizing the earlier conversation…".
3. What changed since the session opened [waits on](changes-in-a-session.md#later), until the agent can start again with nothing running.
4. What ends meanwhile waits in the agent for the summary, and the turn it then begins about it answers in the compacted session. A message waits too, ten minutes at most. Both answered at once are one reply, a paragraph each.
5. No handoff card comes in a chat that waits for more than commands (`Actor::answers_later`): the answer belongs in this conversation.
6. It doesn't [tie the agent](../../architecture/agent-shim.md) to a host that stops: the next one hears its end as a compaction of the agent's own.

**One a wait.** It is noted before it starts, and only a turn, a message or a change allows the next. With a size of the user's own the loop guard (three a day) holds too. In a chat, Stop ends it within 15 seconds and its commands go on, but Claude Code (2.1.354) ends its own workflows and subagents at any Stop, a turn's too. Stopping a thread stops all its work.

## Limits

- A background subagent's steps read as its thread's turn, so that thread is compacted only once the subagent is done.
- The computer isn't kept awake for a chat's work, as it is for a thread's.
- Kimi Code is left alone: once it has compacted, it answers the work that ended meanwhile first, and [refuses the message](../../upstream-agents/kimi-code.md) that waited.
- Only Claude Code tells of its workflows and subagents. Another agent's isn't seen, so its idle stop still ends it, as it did Claude Code's in a chat before 2.65.0.
- Windows tells a program left running only where the agent reports it (Claude Code, and [Codex's commands](../../architecture/native-adapters.md#commands-codex-leaves-running)) or its parent has ended. With any other agent the user's own MCP servers and an open shell count as work: no rebase while the agent runs.
- Unverified: how well a real model keeps to the list (runs were scripted).

## Seeing it

- Savings: [measured](../../reference/prompt-caches.md#held-against-real-use).
- PostHog: `rebase` with `via: in_place` (`jobs_lost`), and `thread_background` with `outcome: lost`.
- Tests: `in_place_tests.rs`, `host/tests/compaction_e2e.rs`, and on the real Claude Code `compact-beside` of the [upstream check](../../guides/test-stack/upstream-agents.md).
