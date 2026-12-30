---
description: Read when you ask why a message between threads, bots or outside apps is delivered and held as it is, or what risk was accepted with that.
---
# Trust domains: the rules

Who may message whom under [the one rule](../trust-domains.md#the-one-rule), with examples, what changed, and what stays open. Written on 2026-12-17, before it was built, and kept as it was: "today" is the day before. How it works now: [message levels](../../architecture/permissions.md#message-levels).

## Contents

- [Rules](#rules)
- [Examples](#examples)
- [Domains](#domains)
- [What changes in today's rules](#what-changes-in-todays-rules)
- [What stays open](#what-stays-open)
- [The sandbox](#the-sandbox)

## Rules

| From → to | Delivered | The recipient's turn | Decided |
|---|---|---|---|
| A thread of this computer → a thread of the same bot (`tell_thread`) | always; the answer goes back to the sender | the recipient's side session, `min` | yes |
| A thread the chat handed out, the user opened or an app started → its bot's chat (`ask_chat`) | always; the answer goes back to that thread | `min` | yes |
| A chat or thread → another bot's thread | never: it messages that bot, which decides whether to pass it on | — | yes |
| A thread of this computer → another bot (`message_bot`) | when it needs that bot's knowledge to go on (prompt rule); the answer goes back to that thread | the other bot's own mode | yes |
| App X → a thread of this computer, X at Allow | always, no card, marked as X's words | its own mode | yes |
| App X → a thread of this computer, X at Auto or Ask | always, no card, marked as X's words | `min`: Auto or Ask for that turn | yes |
| App X's thread on bot A → bot B (`message_bot`) | as X's row for **bot B** says (not its row for A) | `min` with X's row for B | yes |
| App X → app Y's thread | always, no card, unless an app-to-app row denies it | `min`, the row included when there is one | yes |
| App X's thread → another of X's threads | always | its own mode | yes |
| Read or Deny | refused | — | yes |

## Examples

This computer:

- **Your thread asks the bot.** You opened "Fix login" on bot Ann yourself. It calls
  `ask_chat("Which login provider do we use in production?")`. Today that is refused (`not_handed_out`: only the
  chat's own tasks may ask). Now Ann's chat takes it as a turn of its own, answers from its chat and memory, and the
  answer comes back to "Fix login" as a message. Both are Allow: nothing is lowered.
- **Two of Ann's threads ask Bob.** "Fix login" and "Refactor auth" each call `message_bot(Bob, …)`. Both requests
  go into the one Ann ⇄ Bob conversation, Bob answers them one at a time, each marked with the thread that asked
  ("Ann's thread "Fix login" asks: …"), and each answer goes back to its own thread. The second, a long job, Bob takes
  on with `add_task` from that conversation; its report answers the request when it ends.
- **No direct line to another bot's thread.** "Fix login" wants to tell Bob's thread "Deploy" something: there is no
  tool for that (`work_status` lists only Ann's threads, and `message_bot` takes only a bot). It messages Bob, and Bob
  decides whether to `tell_thread` its own thread.
- **When not to ask.** "Fix login" finished a step and wants Bob to know: it says nothing. A thread messages another
  bot only when it needs that bot's knowledge or information to go on, never to report progress or as an FYI.
- **A careful thread and a free one.** "Fix login" runs in Bypass and "Review" in an asking mode, both opened by you.
  They message each other both ways, `reply` included; each works in its own mode.

An outside app X:

- **X at Allow.** X's thread tells your "Fix login" "the API moved to v2". It is delivered without a card, shown as
  X's words ("App X · Allow"), and "Fix login" works on it in Bypass, as it is set.
- **X at Ask.** The same message is delivered without a card. The turn that handles it runs at Ask: "Fix login"'s
  agent is switched to its asking mode for that turn, so every command it wants to run is a card in Ann's chat, and
  it may call only the host tools that read or answer the user, plus the messaging ones below. Once that turn ends,
  "Fix login" is in Bypass again.
- **X at Auto.** As at Ask, but the turn runs in the agent's own auto mode, in the sandbox or not (decided).
- **An answer back.** "Fix login" (Allow) asks X's thread (Ask) with `reply`. Today that is refused (`one_way`). Now
  X's thread answers, and "Fix login" handles the answer in a turn held to Ask.
- **X asks the bot.** X's thread on Ann, at Ask, calls `ask_chat("Has the user picked a database?")`. Ann's chat
  answers it in a turn held to Ask, and may answer from what the user said in their own chat with Ann (decided, with
  the risk known: [what stays open](#what-stays-open)). After that turn Ann's chat works in its own mode again.
- **X asks another bot.** X's thread on Ann, at Ask, calls `message_bot(Bob, …)`. X's row for Bob is Allow: Bob works
  on it as it is set. Were X's row for Bob Read or Deny, the call would be refused, whatever X's row for Ann.
- **Two apps.** X's thread tells Y's thread something. No card: it is delivered, and Y's thread handles it at the lower
  of X's level for that bot and its own. The user wants X kept away from Y and adds the row `app:X → app:Y` at Deny: from
  then on it is refused. A row at Ask would let it through and hold the turn to Ask. The other direction, Y to X, has
  its own row: while Y → X is denied, X can still tell Y something, and hears only that no answer comes.

## Domains

A **trust domain** is a set of senders the host treats as one party: inside it nothing is checked.

| Domain | Members | Its level toward a bot here |
|---|---|---|
| **This computer** | the user, every bot's chat, group chats and two-bot conversations, threads the user, a bot or a routine started, routine runs | Allow |
| **One outside app** (per MCP client id, `app:<id>`) | its own calls and every thread it started (`Task::started_by.client`) | its row for that bot (`Principal::level_in`), narrowed by the call's `accessLimit` |
| **One coding agent session**, **one cloud assistant**, **one other computer** | as today | their rows and network rules, unchanged |

The 2026-12-17 decisions name outside apps. Sessions and cloud assistants start threads over the same MCP tools, so
this plan treats them as apps, each its own domain. That needs a key of its own per
session: `StartedBy` gains the sender's kind and a session's address, since `client` alone is `local` for every session
without a token, and "no check inside one app" would take them all for one. Another computer keeps its network
rules as they are, and its conversations hold the bot's side session there for every turn
([below](host-design.md#conversations-with-other-computers)); that side session is a fork of the user's chat at every level (the
decision in [conversations](../../features/conversations.md#who-talks-from-where)). Only an app's thread asking
its own bot's chat may get the chat's private content (decided).

## What changes in today's rules

| Today | Under this plan |
|---|---|
| A thread messages only threads at its level or below (`above`); down, it can't ask for an answer (`one_way`) | any thread of the bot, both ways; the recipient's turn is held to `min` |
| `ask_chat` only for a task the chat handed out (`not_handed_out`); not under a ceiling | also threads the user opened or an app started; under a ceiling it carries the level, and the chat's turn is held to it |
| `answer_thread` refuses a thread the user started (`users`) | it answers any thread's open question; telling such a thread anything else stays refused |
| `message_bot` from a thread only for a routine's run (`work::acting_as`, `work::thread_reply`) | from any thread; the answer goes back to that thread |
| An app's thread below Allow can't reach a thread without a ceiling, and an app's `thread_send` is refused above its level (`access::within`, `mode_escalation_denied`) | its message is delivered, held to `min`; `thread_steer`, `thread_interrupt` and answering cards keep `within` |
| Two apps' threads at the same level talk freely | they still talk, the turn held to `min`; an app-to-app row can lower or deny one direction |
| Overlap notice: the higher of two levels is told, the lower isn't | the later-started thread is told, always; an app's thread that may not see the other's title is told without it ([below](host-design.md#who-sees-whom)) |
| A turn under a ceiling can't call `ask_chat`, `message_bot` or `answer_thread` (`UNDER_CEILING`) | an app's thread, and a turn held by a message's level, can; what it sends carries the level ([below](host-design.md#what-a-held-turn-sends-on)). Since [conversations](../../features/conversations.md), a held side session can too |
| Sessions without a token are one principal (`local`) | each session its own domain, whatever address it goes by (`Sender::Session`, the one it goes by now) |
| Network rules and letter ceilings | unchanged |
| A conversation with another computer, an app (X ⇄ bot B), a session or a cloud assistant holds every later turn there, the user's included (`conversation.ceiling.*`) | every turn of the bot's side session there, at the level the rules give that side, read again at each turn ([conversations](../../features/conversations.md)) |

## What stays open

- **X's words stay in the session** (decided, known; for another computer, a session or a cloud assistant too, decided
  2026-12-18): only the turn that handles X's message is held; what X said stays in the thread's or chat's session
  (for another computer, the conversation's), and a later turn in Bypass can act on it. Give a thread that talks to an
  app at a low level a careful mode of its own, or end it and start another; set a computer other people can run code
  on to Ask or Deny, or give the bots it reaches a mode that asks first.
- **X may read the user's private chat** (decided): the chat answering X's thread answers from its session, the
  user's private chat with that bot included. An app gets only what the chat says in its answer, at X's level.
- **The receiving turn relies on its ceiling alone** (decided): a message at Auto runs at Auto in this computer's
  threads and chats, which aren't in the sandbox. Nothing but the agent's own auto mode and the tool list holds it
  there. An app's own thread still drops to Ask where its sandbox can't run (#1036).
- **A careful bot asking a free one** (one domain): a bot in an asking mode that reads untrusted text can still be
  told by that text to `message_bot` a bot in Bypass, which acts without asking. Give a bot that reads untrusted
  content a careful mode and no peers in Bypass, or keep it in a group the user reads.

## The sandbox

Stage 0 is built: #1036 (merged 2026-12-14) runs an outside app's threads below Allow in the OS sandbox, with a token
scoped to the thread; where the sandbox can't run, an Auto thread's turns run at Ask. That plan's principle, outside text sandboxed at every
level, doesn't reach this computer's threads and chats, which run outside the sandbox: a message from an app, at Allow
too, is held there by its level only. The rest of the sandbox plan is
[sandbox for outside sources](../../plans/codync-sandbox/outside-sources.md). These stages don't wait for it (decided). Since 2026-12-17 the
Codync sandbox is off by default for a bot's own work; the isolation of #1036 stays on by default, as a per-bot setting
the user can turn off ([decided 10 and 13](../../plans/codync-sandbox.md#decided)).
