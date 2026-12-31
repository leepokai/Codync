---
description: Read before you add or change anything that runs a bot or an agent, or when repo-lint's agent-outside-fallback fails.
---
# Every place an agent runs

**Wherever Codync runs a bot or an agent, it runs on the [fallback chain](../agent-fallback.md), and the next agent gets what it needs to go on.**
There is one chain and two ways down it; nothing else starts an agent (`tools/repo-lint.mjs`, `agent-outside-fallback`).

| Where | Whose list | What the next agent gets |
|---|---|---|
| The bot's own chat: the user's messages, what came home of its talks and work, a follow-up set there, a call's opening | the bot's | a recap or a catch-up of the chat, and what the failed agents did in this turn ([carrying the turn over](../agent-fallback.md#carrying-the-turn-over)) |
| A turn the agent began by itself, in the chat or a thread | the same | the same, asked to check what was left and report |
| A turn cut off by a host restart | the same | the same turn, past the agents it already failed on, but for [one that came back](agent-that-came-back.md) |
| A thread, a plan thread, an outside app's thread, a routine's run | the bot's, or Thread settings' ([threads](../agent-fallback.md#threads)) | the task, the thread's own work and what the failed agents did |
| A side session: a conversation with another bot or thread, a member in a group chat; also its turn on a report, an answer or the watchdog's look | the bot's | a fork on the same agent, else [the handover](session-that-cant-fork.md) |
| A one-off workflow agent | the chosen harness followed by the starter's chain | the same folder, the step and the work already attempted, in a private session |
| A workflow's named bot | the bot's | the step; asked again for a schema it missed, also the reply and what was wrong |
| Naming a bot, titling a call | the bot's, each agent on its cheapest model | the whole request |
| Dreaming | the agent picked for it first, then the bot's, each on the model its rule picks | the whole request |
| `/side` | the bot's | the whole question with the chat's snapshot |

The first seven run through the bot's actor (`agent/bot/fallback.rs`), the last three through `fallback::jobs`
(`chat::oneshot`): a job is one prompt that already holds all there is to know, so another agent starts it from the
beginning. Both skip an agent that rests, move on for the same reasons, and leave the others alone while the computer
is offline. What is a job's own:

- **It rests an agent only for its account**: out of usage or credits (`Reason::of_account`), by the turn's rule
  (`fallback::failed`). A job starts its agent its own way (a sandbox, an empty folder, a cheaper model), so any other
  failure (a start, a sign-in, a busy provider, a hang) only hands that job on: a rest would move every chat on the
  login.
- **Naming and dreaming wait** while every agent rests, and the next turn or run asks again; dreaming also while the
  others are near their limits, with the bot's brake for background work on, read for the agent about to run, not the
  first in the list.
- **It asks each agent once.** One that comes back while the next one works isn't asked again, unlike in
  [a turn](agent-that-came-back.md).
- **A side question and a call's title never wait**, since nothing asks for them again: with every agent resting they go
  to the one that recovers first, as a message does.
- **Limits and rests are those of the model it runs on**: Haiku on Claude Code, but behind a gateway, which may serve
  none, the bot's own (`jobs::Gateways`), so two of its models there are two steps.
- **No agent is freer than the first.** A background job is refused whatever its agent asks for, keeps no session and
  runs in the bot's sandbox, on each of them. A side question keeps the read-only sandbox, the bot's permission mode and
  the ceiling its chat had when it was asked; an agent that can't be held so is passed over (`Unfit`).
- **`/side` says who answered** when it wasn't the bot's own agent, on a line above the answer.
- `job_fell_back` counts them ([analytics](../../reference/analytics-events.md)).

## Exceptions

Each has a reason; a new one needs its own here:

- **Compacting a chat** (the user's `/compact`, the threshold's, while idle) stays on its agent: it shortens that agent's own
  session, which no other agent has.
- **A live voice call's voice** is a provider's realtime model on a key of its own, not a bot's agent. What it hands
  to the bot is a turn like any other.
- **Reading an agent's usage, sign-in and models** asks about that one agent; another's answer would be wrong.

## Saved model and permissions

Codex can open a thread even when its model list times out. The open model remains usable.
Without a usable list, another selection is unanswered (`notStarting`). Only a confirmed
model refusal can clear a saved model. Codex skips an unavailable saved reasoning effort
before the first prompt, keeps the session default and says so in chat. No prompt is resent.
Other refused options report `option_refused` and move to the next step with reason
`optionRefused`. The login stays available. Sign-in, quota and transport errors keep
their own categories.

On handoff, Codex Full access, Gemini YOLO and Claude Code Bypass permissions can use Antigravity Turbo
on the official CLI. The launch still requires an unrestricted turn, a non-plan bot and
no custom command. A permission ceiling only limits the selected mode. Codync's own
Approve automatically does not opt into the CLI flag. An agent request still goes to the user
if Turbo asks for permission.
