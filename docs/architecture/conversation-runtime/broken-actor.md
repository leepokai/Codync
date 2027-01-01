---
description: Read when a chat says "Something went wrong in Codync", when the host's log says a bot's actor broke, when a bot reads as working though nothing runs it, or before you change what a bot's actor holds from one turn to the next.
---

# When a bot's actor breaks

One task of the host runs each bot, thread and side of a conversation: its actor (`host/src/agent/bot/`). A panic anywhere in it ends that task and nothing else. The known cause is a Windows computer out of memory: the system can't start a thread, and tokio's `spawn_blocking` panics in whoever called it. Until 2.68.0 nothing stood behind the actor. Its bot read as working for good, what it was sent reached nobody, and whoever waited for its turn (the user, another bot, a thread's own bot) never heard ([#1796](https://github.com/leepokai/Codync/issues/1796)).

Now the task outlives its actor (`live` in `host/src/agent/bot/revive.rs`). When one breaks, it winds that one up, waits, and starts the next on the same inbox and queue: what the bot is sent meanwhile is read then.

## What becomes of its turn

| It broke | What happens |
| --- | --- |
| At rest | Nothing to tell: the next actor takes the next message. |
| In a turn a host restart would resume | The next actor goes on with it in the same session, [as after a restart](../../features/context-and-memory.md#turns) (`Actor::resume_interrupted`). Where the agent can't open that session again, the chat says that the turn stopped, and a task the bot gave the thread itself begins again in another one, once. |
| In the same turn once more | The turn failed. The chat says **Something went wrong in Codync, so this turn stopped. Send a message to go on.**, the user gets a failed turn's alert, and a thread's task fails for that reason, which its bot reads. |
| In a turn no restart resumes: a page's, a workflow step's, a call's opening | It failed at once, and its round or run goes on from there. |
| In a turn that was being stopped | It stays stopped. |
| With messages taken from its queue and no turn yet | They go first again, once. The second time, the turn they were taken for failed. |
| With anything else taken from its queue and no turn yet: what came of its work, a follow-up, a step | It failed, so the chat says so. What the bot hadn't read yet goes to its next turn. |
| As a turn had just ended | Nothing more: what that turn came to was told. |

A thread whose task still works with nothing left to move it is [asked for its report](../../features/work.md#phases-and-whose-move-it-is).

## Winding it up

First its agent is stopped, so no two ever work in one session: the one it ran, or the one the last host left in its [shim](../agent-shim.md) that it was only taking over. Then its turn ends or is left to the next actor, and then goes what a stop of the host lets go of (its cards, the files it was sending). Each is a step of its own, as what broke the actor may break one of them too.

The next actor starts after five seconds, twice as long each time up to a minute, until a turn of the bot has ended: what broke this one may need a moment to pass. A bot told to stop meanwhile (deleted, its thread let go of, the host stopping) stops.

## What is counted

`bot_actor_died` ([its row](../../reference/analytics-events.md)), with what became of the turn. The panic itself is an exception of the host's own ([error tracking](../../features/analytics.md)), and a turn that failed so sends `turn_finished` with `error` `actor_died`.
