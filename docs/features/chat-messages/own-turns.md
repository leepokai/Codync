---
description: Read when an agent works with no message from the user (a goal of its own, background work that ended), when a bot shows idle while its agent works, or when Stop doesn't end such a turn.
---

# Turns the agent begins by itself

In a bot's own chat such a turn is one of the chat's (`host/src/agent/bot/background_tasks.rs`, `HostTurn::Own`): the
bot reads as working in every client, its steps are in the trace, its approvals are cards under the bot's
permissions as in any turn, Stop ends it, and its last message is a reply that alerts like any other, unless it is
`(pass)`. It may message other bots as any turn does, as many rounds into its chain as the turn before it
(`Requests::start_own_turn`). A message the user sends meanwhile waits for it. One that begins before the running turn
is over goes on as part of that turn, its words a paragraph of their own. In a thread it is the thread's turn
([work](../work.md#background-work-its-agent-reports)).

- The chat's agent is asked for these turns (`Background::OwnTurns`, `_meta.codync.ownTurns`) and what work it runs, so
  its idle stop waits for that; only a thread's is listed.
- When such a turn fails for a reason that moves on (a usage limit, say), the bot's next agent takes it over: with no
  message to send again, it is asked to check what came of the work and tell the user ([the chain](../agent-fallback.md)).

## How each agent tells of one, and stops

Whatever tells of one becomes the same `Event::Task`, of kind `Goal` when the agent goes on towards a goal and `Turn` when it
answers something.

| Agent | When | How the host knows | Stop |
| --- | --- | --- | --- |
| Claude Code | background work ended, or another of the user's sessions messages it ([its own session messaging](../bot-collaboration.md#the-agents-own-session-messaging), off by default) | Codync's adapter tells it | the adapter interrupts it |
| Codex | it goes on towards a goal | Codync's adapter: a turn Codex starts that no prompt asked for (`native/codex/session/own_turn.rs`) | `turn/interrupt`, and the commands that turn left running end |
| Qwen Code | the same | its `_qwencode/start_turn` and `_qwencode/end_turn`, one pair a round (`acp/own_turns.rs`) | `session/cancel` |
| OpenCode | the same | `opencode/goal` in a `session_info_update`: one turn for as long as the goal is `active` | it ignores `session/cancel` while no prompt runs, so the host closes the session (`session/close`), and the next message opens it again |
| Kilo, DeepSeek Harness | the same | nothing tells it: a message, a thought, a tool call or a permission request with no turn running begins one, and quiet ends it (`agent/bot/untold_turns.rs`) | `session/cancel`; nothing answers it, so the turn ends at once |
| GitHub Copilot, Antigravity, Claude Code's own goal | the same | the goal runs inside the prompt, so it is an ordinary turn | `session/cancel` |

- **Rounds.** An agent that works towards a goal in rounds ends one turn and begins the next milliseconds later. The turn's end
  waits a second (`OWN_TURN_REST`), and the next round goes on in the same turn, so the bot doesn't flicker between idle and
  working. Turns of kind `Turn` don't wait: two pieces of background work that end together get a reply each. A message of the user's that waits goes out between two rounds; OpenCode has none, so there it waits for
  the goal's end, and for Kilo and DeepSeek Harness it goes three quiet seconds after a message of theirs (`YIELD`).
- **Quiet.** Kilo pauses some five seconds between rounds, so its turn ends 15 s after its last message, or
  after a call the user refused, of which it says nothing more (`QUIET`).
  DeepSeek Harness says in its goal tools' answers whether it goes on: while it does, only ten silent minutes end the
  turn, and the goal with it (`LONGEST_THOUGHT`). Its goal is also over for the host once the agent stops or closes the
  session: opened again, it doesn't go on by itself.
- **After a Stop.** Codex, Claude Code and Copilot keep their goal, and the next message takes it up again, as a turn that shows
  and stops. Qwen Code, OpenCode, Kilo and DeepSeek Harness pause it.

## Limits

- One begun in another of the bot's sessions (a routine's run) isn't shown: `own_turn_unshown`.
- A DeepSeek Harness goal that ends without a word (its own round limit, an error) reads as working for up to ten
  minutes, unless the user presses Stop.
- Between the end of Kilo's prompt and its next round the bot reads as idle for about five seconds.
- Qwen Code says `cancelled` also of a turn that failed, so such a failure shows as a stop, with no reason.
- A host restart doesn't keep an agent in the middle of one ([agents that outlive a restart](../../architecture/agent-shim.md)).

## What is counted

- `thread_agent_turn` (`chat: bot`) counts these turns.
- `own_turn_unshown` is one no chat showed, because it began in another of the bot's sessions or while a turn of another
  session ran. One begun for a round of a [conversation](../conversations/questions.md) that is over is stopped, and
  counted there too (`earlier_round`).
- `own_turn_after_stop` is one that began within 10 s of the user's Stop of the last: the Stop didn't hold.
