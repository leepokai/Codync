---
description: Read when an agent works with no message from the user (a goal of its own, background work that ended), when a bot shows idle while its agent works, when Stop doesn't end such a turn, or when a host restart cuts one off.
---

# Turns the agent begins by itself

In a bot's own chat such a turn is one of the chat's (`host/src/agent/bot/background_tasks.rs`, `HostTurn::Own`): the
bot reads as working in every client, its steps are in the trace, its approvals are cards under the bot's
permissions as in any turn, Stop ends it, and its last message is a reply that alerts like any other, unless it is
`(pass)`. It may message other bots as any turn does, as many rounds into its chain as the turn before it
(`Requests::start_own_turn`). A message the user sends meanwhile waits for it. One that begins before the running turn
is over goes on as part of that turn, its words a paragraph of their own; one the agent begins
[behind its answer](#behind-an-answer) is a reply of its own. In a thread it is the thread's turn
([work](../work.md#background-work-its-agent-reports)).

- The chat's agent is asked for these turns (`Background::OwnTurns`, `_meta.codync.ownTurns`) and what work it runs, so
  its idle stop waits for that; only a thread's is listed.
- When such a turn fails for a reason that moves on (a usage limit, say), the bot's next agent takes it over: with no
  message to send again, it is asked to check what came of the work and tell the user ([the chain](../agent-fallback.md)).
  Of one towards a goal it hears so, and is asked to tell the user how far that got (in a thread, to finish the task).
  Only Codync's own adapters, Claude Code's and Codex's, say why one failed.

## Contents

- [How each agent tells of one, and stops](#how-each-agent-tells-of-one-and-stops)
- [Behind an answer](#behind-an-answer)
- [After a Stop](#after-a-stop)
- [Across a host restart](#across-a-host-restart)
- [Limits](#limits)
- [What is counted](#what-is-counted)

## How each agent tells of one, and stops

Whatever tells of one becomes the same `Event::Task`, of kind `Goal` when the agent goes on towards a goal and `Turn` when it
answers something.

| Agent | When | How the host knows | Stop |
| --- | --- | --- | --- |
| Claude Code | background work ended, or another of the user's sessions messages it ([its own session messaging](../bot-collaboration.md#the-agents-own-session-messaging), off by default) | Codync's adapter tells it | the adapter interrupts it |
| Codex | it goes on towards a goal, or a subagent has something to say | Codync's adapter: a turn Codex starts that no prompt asked for (`native/codex/session/own_turn.rs`), told once the prompt before it has its answer; a goal's while the thread has an `active` one (`thread/goal/updated`) | `turn/interrupt`, and the commands that turn left running end |
| Qwen Code | it goes on towards a goal, or background work ended | its `_qwencode/start_turn`, whose `source` says which, and `_qwencode/end_turn`, one pair a round (`acp/own_turns.rs`). The first may be a request that asks whether the turn may begin: the host accepts it and shows the turn, which allows no tool call | `session/cancel` |
| OpenCode | it goes on towards a goal | `opencode/goal` in a `session_info_update`: one turn for as long as the goal is `active` | it ignores `session/cancel` while no prompt runs, so the host closes the session (`session/close`), and the next message opens it again |
| Kilo | the same | a message, a thought, a tool call or a permission request with no turn running begins one, and quiet ends it (`agent/bot/untold_turns.rs`) | `session/cancel` ends the turn at once |
| DeepSeek Harness | the same | as for Kilo, plus the goal tools below | `session/cancel` can miss the gap between rounds. The host also closes the session before showing the bot as idle. The next message reopens it. |
| GitHub Copilot, Antigravity, Claude Code's own goal | the same | the goal runs inside the prompt, so it is an ordinary turn | `session/cancel` |

- **Rounds.** A round here is one turn of the agent's towards its goal, not a [conversation's](../conversations.md#names).
  An agent ends one and begins the next milliseconds later. The chat's turn waits a second before it ends
  (`OWN_TURN_REST`), and the next round goes on in it, so the bot doesn't flicker between idle and working. One told
  before the last one's end takes its place: Codex's adapter first ends the commands a stopped round left. Turns of
  kind `Turn` don't wait: two pieces of background work that end together get a reply each. A message of the user's
  that waits goes out between two rounds; OpenCode tells of none, so there it waits for the goal's end. Kilo tells of none
  either: there it goes three quiet seconds after a message of Kilo's (`YIELD`). On DeepSeek Harness it goes right after
  one: that agent sends each message whole and keeps a prompt that comes in a round for its next turn
  (`Capabilities::queues_prompts`), and what it still says in that round is part of the message's turn.
- **Quiet.** Kilo pauses some five seconds between rounds, so its turn ends 15 s after its last message, or
  after a call that failed, such as one the user refused, of which it says nothing more (`QUIET`).
  DeepSeek Harness says in its goal tools' answers whether it goes on: while it does, only ten silent minutes end the
  turn, and the goal with it (`LONGEST_THOUGHT`). Its goal is also over for the host once the agent answers a prompt
  `cancelled`, stops, or closes the session: opened again, it doesn't go on by itself.

## Behind an answer

An agent may begin such a turn in the same moment as it answers a prompt or ends the last round. On the real ones (their
latest builds of 2027-01-01, with the upstream check's scripted model) a goal goes on this soon:

| Agent | Its first round | Each round after |
| --- | --- | --- |
| Qwen Code | up to 15 ms before the answer to the message that set the goal, so it is part of that message's turn | some 0.1 ms after the last one's end, at times in the same write |
| Codex | 10 to 30 ms after that answer | 10 to 25 ms after the last one's end |

A turn's end reaches the bot's actor apart from everything else the agent says, so by itself the host, busy for that moment,
can't tell which of the two came first:

- **The `codync-agent` crate says it.** Ahead of the update that tells of such a turn comes `Incoming::OwnTurn`, with the
  last prompt the agent had answered by then. Codync's own adapters tell of one once the answer before it has gone to the
  host (`answered` in `native/serve.rs`).
- **In a chat, the host first ends the turn that is over** (`Actor::own_turn_comes`, `Ending::NextWaits`), and reads what the
  agent says next after that. So each reply stays its own, and a message that waits goes out before the agent's next turn,
  which then goes on in the message's.
- **In a thread the next one goes on in the running turn**, as its task is one piece of work. It does so when a message
  waits too: a thread's agent stops with its turn, and a goal on Qwen Code or OpenCode with it.

Through 2.67.0 what the host read before it had handled a turn's end was taken for a part of that turn. Two replies could read as
one, and a message to a bot on Qwen Code waited for one more round each time the next had been read first: of 15 sent to the
real agent in the middle of a goal, 8 went out only at the end of the third to the eighth round. Since then all of 25 went out
at the end of the first. One to a bot on DeepSeek Harness waited for three quiet seconds, which never came while its model took
less than that for each step. Since then it goes out as the round that runs ends: with a model that takes 1.5 s for each step,
4 of 4 did within 2 s. With one that answers at once it takes a few rounds (3 to 6 s): the next begins some 30 ms after the
last, and the host looks every 300 ms. What an agent began by itself just before a message's turn started was lost, too.

## After a Stop

A Stop ends the turn that runs, and holds for what the agent would go on with (`host/src/agent/bot/after_stop.rs`).
Between two rounds nothing runs that a cancel could end, and the next can begin while a cancel is on its way. So the Stop
holds in its session until the user, a task, or someone in a group or a [conversation](../conversations.md) writes there
again:

- **A round that begins after it is stopped as it begins**, and told so again on every tick (300 ms) until it ends, since
  Qwen Code drops a cancel that comes before its round runs. The chat says "Stopped." once for each Stop.
- **A round no chat shows is stopped too** (a *New session* or a rewind left its session, or a turn of another session
  runs), since nobody could stop it later. It is told only as it begins: on Qwen Code, which can drop that cancel, one may
  run to its end before the next is told.
- **Kilo and DeepSeek Harness, which tell of no round, hear of a Stop between two at once**: Kilo by `session/cancel`, which
  pauses its goal and ends the subagents it runs in the background, DeepSeek Harness by the close of its session. On Kilo
  the chat says nothing of it, as no turn ran. Kilo doesn't say what a turn of its own is about either, so there a Stop
  holds for only ten seconds (`AFTER_STOP`), longer than its pause: a turn that begins later shows. What either agent says
  within three seconds of a Stop (`TRAILING`) is taken for the end of what was stopped, and begins no turn.
- **A cancel names the agent's own turn it is for** (`_meta.codync.ownTurn`): that one may be over by then, and Codex's
  adapter takes a cancel that finds nothing running for the next message's.
- **A prompt of the host's own** (news of a task, a follow-up) doesn't lift it. When it has the agent take the goal up
  again, that round ends and the answer to the prompt stays.
- **An answer to background work** (kind `Turn`) still shows.

The next message takes the goal up again on Codex and Copilot, as a turn that shows and stops, and leaves it stopped on
Qwen Code, OpenCode, Kilo and DeepSeek Harness (the upstream check's
[`goal`](../../guides/test-stack/upstream-agents.md#scenarios-only-some-agents-run)). No check covers Claude Code's own goal
or Antigravity's.

Through 2.67.0 a Stop between two rounds reached no agent, and the next began. That gap is about five seconds on Kilo, up to
300 ms on DeepSeek Harness, under 200 ms on OpenCode and 100 ms or less on Codex. Qwen Code has none, since it begins a round
as it ends the last: there a Stop that crossed that moment was lost. On OpenCode one Stop in ten of a running goal also took 15 s
and ended its process (6 of 59, 2.7.0): its last word of the goal, read once the session had closed, was taken for a new turn.

## Across a host restart

A thread on Claude Code spends most of a long task in such turns, one after each piece of background work. A restart, a crash
or an update in the middle of one goes as in a turn a prompt began:

- **The agent works on in its [shim](../../architecture/agent-shim.md)**, and the next host takes the turn over where it is
  (the actor row's `own_turn`): what the agent says next lands on it, and its end is the one the agent tells.
- **Where the agent stops with the host, the turn is resumed** in its session, told of the restart, by the mark every running
  turn has (`Inflight`; its `own` says that a chat's was one of these). That is so on Windows, where the agent runs without a
  shim, and where the next host wouldn't see the turn end (`Actor::own_turn_to_leave`): on Kilo and DeepSeek Harness, which
  don't tell it, while the prompt it joined still runs or once that ended other than well, and in the second between two rounds.
- **Not resumed**: a thread's whose task is over, since nobody waits for it. A [conversation](../conversations/restart.md)
  side's has no mark: its round goes on with it.

Through 2.67.0 such a turn was never marked, and its agent always stopped with the host: a restart had the thread's task
start again from its brief, or, the second time, fail with "the computer's Codync restarted while it worked"
(on 2026-12-31 a thread lost its work so, while three others beside it went on), and a chat never heard the rest.

## Limits

- One begun in another of the bot's sessions ([a workflow step's](../workflows.md)) isn't shown.
  A routine's run works in a thread, where it is the thread's turn.
- A thread's agent stops with its turn, and a goal with it: on Codex, Kilo and DeepSeek Harness, whose next round begins after
  the answer, as the message that set the goal is answered; on Qwen Code, as a message to the thread goes out between two
  rounds, for which it may wait one more round or a few ([why](#behind-an-answer)).
- A Stop doesn't end the goal itself on Codex and Copilot: the next message may start it again.
- A Stop isn't handed over: when the host restarts right after one between two rounds, the next goes on.
- A fallback isn't given the goal: it stays in the session of the agent that had it, so in a chat the next agent only
  reports on it.
- A DeepSeek Harness goal that ends without a word (its own round limit, an error) reads as working for up to ten
  minutes, unless the user presses Stop. So does a turn of Kilo's whose last step is a thought or a call that went well.
- Between the end of Kilo's prompt and its next round the bot reads as idle for about five seconds, and no client offers
  **Stop** while it does.
- Qwen Code says `cancelled` also of a turn that failed, and OpenCode's goal says only that it isn't `active` any more
  (`acp/own_turns.rs`): such a turn ends with no failure notice, and no fallback takes it over.

## What is counted

- `thread_agent_turn` (`chat: bot`) counts the chat's turns an agent began: rounds that went on in one, and one that
  joined a running turn, aren't counted apart.
- `own_turn_unshown` is one no chat showed, because it began in another of the bot's sessions or while a turn of another
  session ran (never on Kilo and DeepSeek Harness, which don't tell of theirs). One begun for a round of a
  [conversation](../conversations/questions.md) that is over is stopped, and counted there too (`earlier_round`). So is one
  a Stop [holds](#after-a-stop) for (`other_session`, `busy`).
- `own_turn_before_message` is a message of the user's that still waited as the agent began its second turn by itself in the
  running one (on DeepSeek Harness: as it went on after a second pause; Kilo's can't be told from a slow word). One round may go
  ahead of a message sent just as the last ended. In a chat two are a failure; in a thread they still happen, as the limit
  above says.
- `own_turn_after_stop` is a goal that went on although its agent was told to stop in two rounds it began after the user's
  Stop: a third began. Two are no failure, since Qwen Code drops a cancel that comes as a round begins or ends.
- `stop_between_rounds_lost` is a Stop pressed again, in a turn the agent began within 10 s of one pressed while no turn
  ran: that one was lost.
