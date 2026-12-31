---
description: Read when you ask why the host stamps, joins, holds or passes on a message's level the way it does.
---
# Trust domains: how the host does it

The host's side of [trust domains](../trust-domains.md). Proposed throughout, unless marked decided. Written on 2026-12-17, before it was built, and kept as it was: "today" is the day before. How it works now: [message levels](../../architecture/permissions.md#message-levels).

## Contents

- [A message's level](#a-messages-level)
- [The turn's ceiling](#the-turns-ceiling)
- [Messages that arrive while a turn runs](#messages-that-arrive-while-a-turn-runs)
- [What a held turn sends on](#what-a-held-turn-sends-on)
- [Asking the bot's chat (decided)](#asking-the-bots-chat-decided)
- [Messaging another bot from a thread (decided)](#messaging-another-bot-from-a-thread-decided)
- [Who sees whom](#who-sees-whom)
- [App-to-app rows (decided)](#app-to-app-rows-decided)
- [Agents that can't hold the ceiling](#agents-that-cant-hold-the-ceiling)
- [Conversations with other computers](#conversations-with-other-computers)
- [Host restart](#host-restart)

## A message's level

- **Stamped on the entry.** Every message a thread or chat gets from another party keeps its level in its `data`
  (`level`, beside `fromThread`, `mcp` or `relay`), a request in a conversation too, whose
  [round](../../features/conversations.md#the-one-rule) is held to it. It is never kept only in memory, so a restart, a fallback agent and a resend can work it
  out again.
- **What a message carries** is the lower of:
  - the sender's domain level toward the recipient's bot: Allow for this computer; for app X its row for that bot,
    read when the message is sent (decided: the row for the bot the message reaches, not the one the thread is on),
    as the app's own `message_bot` reads it (`Asker::level_on`), and, to another app's thread, the app-to-app row
    when there is one; and
  - the **carried level** of the sending turn: the lowest level among the messages that turn is handling, Allow when
    it handles none (below).

  So "Fix login" (Allow) handling X's message at Ask, and telling "Review" about it, sends at Ask. Without the
  second part a held turn could pass X's words on at Allow.

## The turn's ceiling

- **One ceiling a turn**: the lower of the thread's own ceiling (`work::ceiling_of`: an app's thread at its level,
  every other thread at Allow) and the levels stamped on the entries the turn handles.
- **Worked out in one place**, `Actor::hold_turn` (`agent/bot/turn.rs`), for every kind of turn: from what the queue
  took it with, what it reads in its room, its conversation's rules and the thread's own ceiling, again once a fallback
  agent is chosen and once its prompt is settled ([message levels](../../architecture/permissions.md#message-levels)).
- **The rest stays as it is**: the agent's mode is lowered for the turn (`sync_mode_under`, `Modes::under`), nothing
  is approved for it (`Ceilings::own_action`), and it may call only the tools a ceiling lets through. Next, the queue
  sets the ceiling back to Allow (`next_in_queue`), and the session's own mode comes back before its next turn
  (`lowered_from`). That is the decided "only that turn".
- **Background work** the held turn left running is held to its ceiling until the next item in the queue, as today.

## Messages that arrive while a turn runs

- **Joining the running turn** (`steer`: `Actor::hand_to_agent`, `_session/steering`) only when the message's level is
  at or above the turn's ceiling: the turn is already as strict as the message needs. Your turn at Allow
  never takes X's message at Ask. While "Fix login" runs a turn at Ask for X, your message waits as any does; Send now
  hands it into that turn, where it is worked on at Ask too.
- **Never stopping a turn for it.** A message below the running turn's ceiling waits and runs as a turn of its own
  once that turn ends, as a message from another thread already never stops a turn (`work::never_interrupts`). An
  app's `send_message` with `now` into its own thread follows both rules.
- **Several messages waiting**: in the order they came. Consecutive ones with the same level are one turn, as today's user
  messages are; a different level starts a new turn, as another computer's replies already do (`Queued::BotReply`
  batches only replies at one level). So your waiting message and X's never open one turn together.
- **The task stays open** while such a message waits (`thread::unheard` counts every queued message), so a thread
  doesn't report before it has handled it. If that turn is the task's last, its last message is the report
  ([below](#what-a-held-turn-sends-on)).

## What a held turn sends on

Every way a held turn's words leave it carries its level, or is refused:

| Way out | Under a held turn |
|---|---|
| `tell_thread` | sent, carrying the turn's level (exempt from the tool list, as today) |
| `ask_chat` | sent; the chat's turn is held to it |
| `answer_thread` (the chat answering a thread's question) | sent, carrying the level, only to the thread whose question this turn answers |
| `message_bot` | sent; the request carries the level for the recipient's turn only. Within this computer it holds that turn, not the conversation (unlike another computer's, which holds every later turn there) |
| The task's report (the turn's last message, when the task ends) | carries the level: the chat's report turn is held to it, as a conversation's reply already carries its ceiling (`conversation::carry`) |
| A routine run's result | posted as the routine's message, no turn: nothing to hold |
| `add_task`, `edit_memory`, routines, follow-ups, dev servers, skills, the bot's profile, `manage` | refused, as under every ceiling (`UNDER_CEILING`) |

`UNDER_CEILING` (`chat/team/ceilings.rs`) gains `ask_chat`, `message_bot` and `answer_thread` for a turn held
by its thread's own level (an app's thread) or by a message's. A turn held by its conversation (another computer's
network rule, app X ⇄ bot B) keeps today's list, so what is asked there stops there. The refusal text (`Ceilings::check_tool`) and the prompt's caution
(`team::caution`, "the user's access rules hold this turn to a lower level") names them all.

## Asking the bot's chat (decided)

- `ask_chat::put` lets the threads the user opened and an app started ask too, not only the chat's own tasks
  (`Source::own` in place of `is_bot`). A routine's run, a plan thread and a thread without a bot are unchanged.
- The question is a turn of the chat (`Queued::TaskAnswer`), which gains the question's level: an app's thread's
  question holds that turn to `min(X's level, the chat's mode)`.
- The prompt (`prompts::question`) says whose thread it is: one the chat handed out, one the user started (the chat
  doesn't see those otherwise), or app X's thread, whose words are framed as X's (`<outside_app>`).
- `answer_thread` (`ask_chat::route`, `tools::the_bots`) answers any thread's **open** question. Telling a thread the
  user or an app started anything else, and `forUser`, stay refused.
- The chat may answer from its own session, the user's private chat with it included (decided). Only for app X's
  threads on that bot; a bot's conversation with X below Allow (`message_bot`) still never starts as a copy of the chat.

## Messaging another bot from a thread (decided)

- **This computer's threads**: `work::acting_as` lets every thread of a bot act as its bot for `message_bot`, not only
  a routine's run. The thread then needs the `team` server, which a thread on the bot's own work or the user's doesn't
  get today (`session.rs`, `bots_own`): it gets that server with `message_bot` and `list_bots` only. What a run does
  today generalizes: the request keeps the thread's task (`Record::run` becomes `Record::thread`), the thread waits for
  the answer as for `ask_chat` (`rounds::waits`), the answer reaches it as a message and reopens it once it ended
  (`thread_reply`). The time limit and the brake on rounds stay as for a run.
- **One conversation**: every thread of A asking B uses the one A ⇄ B conversation (decided). B answers one request
  at a time, as it does today; each request names the thread that asked (`Record::thread`, in B's prompt and in the
  link rows).
- **When**: the threads' instructions (`work::BRIEF`) say a thread messages another bot only when it needs that bot's
  knowledge or information to go on, never for progress or as an FYI (decided: a prompt rule, no host check).
- **App X's thread**: its `message_bot` goes the way of the app's own `message_bot` (`assistant::message`): X is the
  sender, X's row for bot B decides (decided), and the conversation is X ⇄ B, X's own with B, never A ⇄ B. That keeps
  X's words out of the conversation between your two bots, and keeps today's rules for a
  conversation with X: below Allow it never starts as a copy of B's chat, and every turn there stays held to X's level. The answer goes to the thread instead of X's mailbox (`Back::Assistant` gains the
  thread). Today an app's thread below Allow has neither the `team` server nor a grant for it (`app_server`,
  `sandbox::Grant::allows`); both widen to `message_bot` and `list_bots` only, with the call checked again as X on the
  host.

## Who sees whom

- `work_status` lists, for a thread of this computer, every working thread of its bot, an app's included. For an app's
  thread, it lists that app's threads on the bot, and the others only when the app has the `allThreads` scope, which
  already lets the app itself see them (`threads::sees`). Another app's threads are listed with their id and the app's
  name only, no title (decided). The scope limits what is listed, not what is delivered: a message to a thread whose id
  X has (it wrote to X's thread first) goes through.
- The overlap notice always goes to the later-started thread (decided). An app's thread that may not see the other's
  title gets the notice without it: the files and the other thread's id.

## App-to-app rows (decided)

- **No row: it goes through**, at the one rule's `min`. No card is ever raised for it.
- **A row `app:X → app:Y`** in the access rules, one direction each, takes the same levels as an app's row. It only
  makes things stricter: its level joins the `min`. At Read or Deny that direction is closed, answers included.
- **Where it applies**: X's thread to Y's thread (`tell_thread`, and the answers to it), and X's own `thread_send` to Y's
  thread through its `allThreads` scope.
- **An answer is checked when it goes back**: the row that way, as it is then, holds it, and at Read or Deny X's thread
  hears only Codync's own word that no answer comes (`team::heard`), also after a restart. X can still tell Y something
  while Y → X is closed, and neither side's session reads the lines of a side closed to it (`conversation::closed_to`).
- An `app:` target never matches a bot, and a row to a bot never matches an app.

## Agents that can't hold the ceiling

- A task keeps words passed on for a session that starts it again, and those have no level. So held words are never
  kept: a working thread only gets the message, and a held answer to a task set aside goes to its bot's chat.
- An agent with no mode careful enough fails the turn today (`Actor::none_careful`), and a thread's failed start ends its
  task (`start_failed` → `end_task`). A message must never fail the recipient's task. So the host checks before it
  delivers (`Modes::under` on the agent's known modes) and refuses with `cant_hold`. Found only at the turn's start (a
  fallback agent, modes not read yet), the message fails, the sender hears so, and the recipient's task goes on.
- **Fallback agents**: the ceiling comes from the stamped levels, so a fallback step runs under it or is skipped
  (`ModeMissing`), as today. A turn held to Auto on an agent without Auto runs at Ask, and its message says so (`held`).
- **Turbo**: Antigravity's launch flag can't be lowered, so a held turn on it restarts its process first
  (`enforce_turn_turbo_boundary`), as for a network ceiling today.

## Conversations with other computers

Superseded by [conversations](../../features/conversations.md) (built in its PR 1): a conversation with a bot on another computer,
an outside app, a session or a cloud assistant holds every turn of the bot's side session there to the level the
rules give that side, read again at each turn, instead of the turn that handles its text (the 2026-12-17 decision
to hold only that turn, `Hold::away`, `conversation::limited`, the levels kept on requests and the `feat/turn-background-held`
branch are gone). A request whose turn was running when the host restarted still ends failed until
[host handoff](../../plans/host-handoff-state.md) phase 3.

## Host restart

- A turn under a ceiling isn't resumed today: the ceiling lived in memory (`Actor::resumes`). With the level on the
  entries, the running mark (`Inflight`) keeps the turn's ceiling, and the turn resumes under it. A thread's turn that
  was handling X's message is resumed held, not ended as lost.
- A turn on a message between this computer's own threads and bots resumes at the stricter of its mark and this computer's
  own row as it is now.
- A waiting message goes to its thread or chat again, still at its level (`messages::hand_on_queued`). Only one whose
  thread no longer works on its task fails. A message between two threads is a request of their conversation: a
  restart ends it as interrupted, and the thread that sent it hears so as its answer.
