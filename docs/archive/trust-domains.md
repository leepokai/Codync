---
description: Read when you ask why a message between threads, bots and outside apps is never refused for its level but held to the lower one, or before you change that rule.
status: built
updated: 2026-12-28
---
# Trust domains

**Now:** [message levels](../architecture/permissions.md#message-levels), [message fields](../architecture/permissions/message-fields.md), [access rules](../features/codync-network.md#access-rules) and [conversations](../features/conversations.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [The one rule](#the-one-rule)
- [Stages](#stages)
- [Why this model](#why-this-model)
- [The rest of the design](#the-rest-of-the-design)

## Goal

The user's own threads, chats and bots talk to each other without checks, and an outside app's words reach them without a card, yet never make an agent act more freely than the user lets that app. Reached when every message carries its source's level and the turn that handles it is held to it, in the host and every client. The sandbox was out of scope: its plan is [sandbox for outside sources](../plans/codync-sandbox/outside-sources.md).

`ask_chat`, `answer_thread`, `message_bot` and `tell_thread` in this plan are `send_message` now ([what comes back](../features/conversations/why-what-comes-back.md)).

## Decided

- 2026-12-17: **A message carries its source's level, and the turn that handles it is held to the lower of that and the recipient's own mode**, answers too. Nothing is refused for being lower. Why: on this computer every party is the user's, so a check there only costs, and one rule covers everything else ([why this model](#why-this-model)).
- 2026-12-17: **This computer is Allow**: no one on it checks anyone. Why: every party there is the user's.
- 2026-12-17: **Only the turn that handles the message is held**; after it the recipient works in its own mode. Why: not recorded. Replaced on 2026-12-18 for conversations with another computer, an app, a session or a cloud assistant: every turn of the bot's side session there is held ([conversations](../features/conversations.md)).
- 2026-12-17: **Read and Deny send nothing.** Why: a thread never runs at either, and an access row at either refuses.
- 2026-12-17: **No check inside one app**: its threads talk to each other as this computer's do. Why: one app is one party.
- 2026-12-17: **An app's message goes by its row for the bot it reaches**, not for the bot its thread is on. Why: not recorded.
- 2026-12-17: **No direct line to another bot's thread**: a thread messages that bot, which decides whether to pass it on. Why: not recorded.
- 2026-12-17: **A thread messages another bot only when it needs that bot's knowledge to go on**, never for progress or as an FYI. A prompt rule, no host check. Why: not recorded.
- 2026-12-17: **All of bot A's threads that ask bot B use the one conversation between A and B.** Why: not recorded.
- 2026-12-17: **An app's thread may ask its bot's chat, which may answer from the user's private chat.** Why: not recorded; the risk is known ([what stays open](trust-domains/rules.md#what-stays-open)).
- 2026-12-17: **A turn held to Auto runs at Auto in the sandbox or not.** Why: not recorded; the risk is known ([what stays open](trust-domains/rules.md#what-stays-open)).
- 2026-12-17: **An app's words stay in the session that read them.** Why: not recorded; the risk is known. On 2026-12-18 decided for another computer, a session and a cloud assistant too.
- 2026-12-17: **Apps reach each other without a card, with an optional row per direction** that only makes it stricter, checked again when an answer goes back. Why: not recorded.
- 2026-12-17: **Coding agents' sessions and cloud assistants are each a domain of their own.** Why: they start threads over the same tools as apps, and all sessions without a token would otherwise count as one party.
- 2026-12-17: **The overlap notice goes to the later-started thread**, without the other's title when it may not see it. Why: not recorded.
- 2026-12-17: **Another app's threads are listed with their id and the app's name only.** Why: not recorded.
- 2026-12-17: **The built-in defaults show in the access rules, can be changed and put back**, this computer's own row too; an app without a level of its own follows the Any app default ([default rules](trust-domains/clients-and-tests.md#default-rules)). Why: not recorded.
- 2026-12-17: **The stages don't wait for the sandbox plan.** Why: not recorded.

## Parts

| Part | State | Pull request |
|---|---|---|
| 0. Sandbox for app threads | built | #1036 |
| 1. Levels on messages | built | #1116 |
| 2. Threads ask their bot's chat | built | #1129 |
| 3. Threads ask other bots | built | #1130 |
| 4. App-to-app rows | built | #1131 |
| 5. Clients: whose words, the thread that asked, the default rules | built | #1157, #1172, #1191 |
| 6. Conversations with other computers held for one turn (every turn of the side session is held instead, #1247) | dropped | |

## Open decisions

None.

## Not doing

- A card for each message of an app below Allow, or a list of approved pairs: the held turn does their job.
- Refusing a message because its sender's level is lower: it is handled lower instead.
- Sandboxing this computer's threads that get an app's message: its level alone holds them ([the sandbox](trust-domains/rules.md#the-sandbox)).

## The one rule

**Decided**: a message carries its source's level. The side that gets it handles it in a turn held to
`min(the message's level, its own mode)`. Answers follow the same rule. This one rule replaces both checks between
threads today: `peer::check_target`'s `above` (a thread can't message one above its level) and `one_way` (a message
down can't ask for an answer). Nothing is refused for being lower; it is handled lower instead.

- **Level** is the scale of the [access rules](../features/codync-network.md#access-rules):
  `deny < read < ask < auto < allow`. As a ceiling ([levels](../architecture/permissions.md#levels)): at Ask every
  request the agent makes is a card; at Auto the agent's own auto mode runs and what it asks is a card; at Allow the
  agent's own mode decides.
- **This computer is Allow.** The user, every bot's chat, group chats, two-bot conversations, and every thread the
  user, a bot or a routine started send at Allow. So on this computer the rule changes nothing: no one checks anyone,
  and each recipient works in its own mode (decided).
- **An outside app sends at its level** on the bot the message reaches: its row in the access rules, `app:<id> → bot`.
- **Only that turn is held** (decided). Once the turn that handles the message ends, the recipient works in its own
  mode again.
- **Read and Deny send nothing** (decided). A thread never runs at either, and an access-rule row at either refuses.
- **No check inside one app** (decided): app X's threads talk to each other as this computer's do.

## Stages

0. **Sandbox for app threads**: built (#1036).
1. **Levels on messages** (host): **built.** Stamp levels, the turn's ceiling from them, the queue and steering rules,
   the restart mark, levels on reports and answers; `StartedBy` tells sessions apart; `above` and `one_way` give way to
   `min`; `thread_send` delivered under `min`; held permission cards drop `allow_always`; `work_status` scopes and
   title redaction; overlap notice notifies the later-started thread.
2. **Threads ask their bot's chat**: **built.** `ask_chat` from the user's threads and an app's, its level on the chat's
   turn, `answer_thread` to them, the question's row in the chat (`threadAsk`), `held` on a message and `titleHidden`.
3. **Threads ask other bots**: **built** ([asking another bot](../features/work.md#asking-another-bot)). `message_bot`
   from every thread but a plan thread, the answer back to the thread that asked (`thread_reply`), one conversation a
   pair with each request naming its thread (`data.fromThread`), the prompt rule. For an app's thread: its `team` server
   and grant, and the app's rule for the target bot. A network-held answer now reaches the thread at its level too,
   where it went to the chat before.
4. **App-to-app rows** (host): **built** ([access rules](../features/codync-network.md#access-rules)). The rows, their
   storage and API (`toKind`, `targets`); they hold the app's other calls on the other app's threads too
   (`thread_steer`, `thread_interrupt`, answering cards).
5. **Clients and docs**: **built** on iOS, Android, desktop and the TUI: the source line, the held turn, the question's
   row, the asking thread in the two bots' conversation and the rows in the access rules.

6. **Conversations with other computers**: superseded by [conversations](../features/conversations.md), which holds the side
   session for the whole conversation ([how it was planned](trust-domains/host-design.md#conversations-with-other-computers)).

## Why this model

Six ways were weighed on 2026-12-15 for threads and bots of different levels: (a) today's rules, (b) the lower of two
levels, (c) a card for every message going up, (d) words only going up, (e) a per-pair allow list, (f) no checks on
this computer and checks only for outside parties. The design uses (f), in domains: on this computer every party is
the user's, so a check there only costs. On 2026-12-17 the maintainer made the rule between domains (b), as one rule for
everything: a message is never refused for its level, the turn that handles it is held to the lower one. That drops
the old plan's card for an outside app below Allow and its per-pair approval, and lets answers go back to a thread
that asked.

## The rest of the design

- [The rules](trust-domains/rules.md): who may message whom, examples, domains, what changed, what stays open.
- [How the host does it](trust-domains/host-design.md): a message's level, the turn's ceiling, joining turns, what a held turn sends on, restarts.
- [Clients, analytics and tests](trust-domains/clients-and-tests.md): the screens, the default rules, what was to be counted.
