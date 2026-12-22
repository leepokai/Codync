# Unified conversations

**Status: approved 2026-12-22, not built.** This page is the plan. The feature docs describe what runs today, and each
part moves there in the pull request that builds it. All six pull requests ship together or not at all.

Every talk between agents becomes one kind of conversation: bot ⇄ bot, thread ⇄ thread, a bot ⇄ its thread, an outside
party ⇄ a bot or thread, and groups. Forks do the talking. A bot's chat and a thread hear only conclusions.

## Words

| Term | Meaning |
|---|---|
| **home** | A bot's own chat with the user, or a thread's own session |
| **fork** | A copy of a home that talks for it, for one round (today's side session) |
| **page** | What one set of participants said to each other over time. A group the user made is its own page, even when a page of the same bots exists |
| **round** | From someone opening a subject on a page until nobody has a turn left to take. `Round` in code; a message carries `data.round` |
| **conclusion** | What a fork hands its home with `report_conclusion` |

## Before it starts

1. The one-tool change (`send_message` for bots, threads and outside parties, branch `codync/message-bot-send-message`) is
   merged. This plan uses its names.
2. 2.65.0 is released. This ships as 2.66.0, and no release is cut from `dev` between the first and the last pull request.
3. The user approved a mockup of every client. No product code before that.
4. Usage is measured on the current version with the test tool of the first pull request.

## Rules

1. **Forks talk, homes open.** A home says only the opening line: a task, a question, a correction, a report. Each opens
   a round of its own. There is no exception for a bot and its thread. A task's words (`add_task`, a new brief,
   `intent: "resume"`) are the thread's work itself, since the thread is born of them.
2. **One page per set of participants**, divided into rounds. A settled round's forks are gone; the next round forks the
   homes as they are then.
3. **Everyone on a page reads the same.** Access levels are the only exception.
4. **Only `send_message` wakes another bot**, one or several at a time. Bots stop using @; the user's @ stays. In a group
   the message is in the open, and there is no private message between two members.
5. **Whoever asked wakes once**, when everyone it asked has answered, failed or passed.
6. **An outcome goes back to where it was asked**, one level at a time.
7. **A round settles when nobody has a turn left to take**: no turn runs or waits (the asker's turn on the answers
   included), no question is open, no card waits.
8. **The fork decides** whether to submit a conclusion and whether to wake its home (`now`). The host steps in only when
   a fork failed, handed-out work ended without a conclusion, or a thread waits for the answer.

Agents get guidance, not limits ([guide, don't fence](../architecture/overview.md#guide-agents-dont-fence-them)). What
stays hard is access levels, data isolation, the network's flood guard and the brakes the user turns on.

## Who speaks in a group

- A message naming members (an @, or a reply to one's message) wakes those. `@all` wakes everyone.
- A message naming nobody wakes one member: the last one that answered there, or the first in the list in a new group. It
  brings in others with `send_message`.
- **If that member passes or fails, the next one takes it**, so the user is never left without an answer. A reaction
  counts as an answer, so a "thanks" doesn't go round the whole group. When every member passed, the room says so in one
  quiet line.
- One speaker at a time. Whoever speaks finishes, then the user's newest message is taken, then the others in order, each
  reading what is new first. After ten minutes the next one goes on; the slow one isn't stopped, and its answer still
  reaches whoever asked.
- Other pages, and other rounds of a two-sided page, run at the same time. Queuing them could deadlock: Dan waits for Bo,
  Bo for Cy, and Cy asks Dan.

## Nested questions

A fork that asks someone outside its page is itself the asking side there: it isn't forked again. The one asked answers
from a fork of its own. The answer returns to the same asking fork.

When the inner round settles, only the asked side may hand its home a conclusion. The asking fork submits when its own
round settles. The outer round waits for the open question, not for the inner round, so neither waits for the other.

A task under way doesn't keep a round open. Its report opens a round where the task was handed out. The exception is a
question someone still waits on: it stays open until the work it needs is done (`conversation::busy`, as today).

## Delivering conclusions

| Case | A bot's chat | A thread |
|---|---|---|
| Submitted | A card when the round settles; the chat's next turn of any kind reads it | Read at its next step once the round settled |
| Submitted with `now` | At once, waking it | At once, at its next step; an answer to its own question reopens it if it ended |
| The fork failed | The original words, waking it | The original words, or why there are none |
| Nothing submitted | Handed-out work: a quiet card with the report. Otherwise nothing | The original answer if it waits for one. Otherwise nothing |
| Words sent to a thread with `now` | – | The original words always reach it, with the fork's conclusion if there is one |

- A quiet card makes the chat unread (the white dot) and never pushes.
- The host can't tell a correction from a question, so without `now` the thread's fork judges whether its home should
  know.
- What reaches a thread carries the opening words verbatim, so a correction isn't lost in the retelling.
- A conclusion may be replaced until the round settles. One already sent with `now` stays; the prompt asks not to repeat
  it.
- Each delivery has a fixed id, so a retry or a restart never delivers twice.

## Forks, prompts and the cache

- A fork's id names its round (`groupchat-<page>.<member>.<round>`), so one member can take part in two rounds of a page.
- A fork copies its home's instructions, tools and history to the byte
  ([append-only](../architecture/prompt-format.md#append-only)). Everything about the round comes after.
- On entering a round it hears once: what the page is, its participants with the address `send_message` takes for each,
  the rules, and the newest 24 messages with how many were left out. Older ones are read with `search_history`
  (`where: "here"`). Tool steps aren't among them.
- Each later turn carries only new messages. A member who joined or left, or a changed name, description or About, is one
  added line. The `rounds` row keeps what each fork was last told, written once it was sent.
- After a compaction all of it is said again from the current state, as the fork note is (`fork_note_due`). This has to
  cover agents that can't fork too: today the note is only for sessions that really are forks.
- Messages of the round are shown whole. The 2,000-character clip goes; an older excerpt that is shortened says so.

The shared guidance, one text for rooms and two-sided pages (a draft, tuned with real agents):

```text
You are a copy of your own chat (or thread), here to talk for it. Everyone in this conversation reads the same messages.
Use send_message to bot:<id>, one or several, to bring in whoever you need; nothing else you write wakes anyone. When
everyone you asked has answered or failed, you get one turn with all of it.
Your own chat hears nothing of this unless you call report_conclusion. Call it when your chat should know something, and
again if that changes. now: true wakes it at once; leave it out when it can wait. For work your chat handed out, check
work_status: if this was the last piece, that is usually worth now. What you already sent with now needs no repeating.
Ask only what you need, and reply "(pass)" when you have nothing to add.
```

## Access levels

- The level belongs to the round, not the page, so two bots no longer get a second page per floor.
- A fork runs at the strictest of the rules now, what the round's opener carried, and everything it has read in the
  round. It never loosens within a round.
- A member that reads a message held lower is held to it. One whose agent can't be held sees only that a message is
  there.
- A restricted message of an earlier round shows only that it is there. Otherwise one of them in the newest 24 would hold
  every later round.
- Conclusions go home framed with their level, and a bot's chat is never held, both as today.

## Tools and wire

| Item | Change |
|---|---|
| `send_message` | `to` takes one recipient or several, and answers with each one's status. Members of the group are asked in the room; local bots outside share one page and answer in turn; a thread, an outside party or a bot elsewhere each gets its own page, since rules are per pair |
| `now` on `send_message` | Threads only: the thread itself reads the words |
| `replyTo` | Not needed between local forks. Letters and outside parties keep it |
| `report_conclusion` | Takes `now`, works in groups, may be repeated |
| `search_history` | `where: "here"` reads the page the fork is on. No new tool |
| Messages | `data.round {id, n}`; `data.request.to` is a list with a status each |
| Page row | `conversation.rounds`: the open and recent rounds with topic and state |
| Conclusion card | `data.conclusion.delivery`: `quiet`, `now`, `failed` or `unreported` |

`minApp` and `minHost` rise with the release ([compatibility](../reference/compatibility.md)); there is no compatibility
layer. Letters between computers keep their format.

## Data and upgrade

A `rounds` table holds the page, number, opener, parent round, level, state, topic, and per participant what it read,
was told and submitted. The upgrade:

- turns waiting conclusions into the new form, still waking;
- lets requests under way end or be sent again by today's restart rules;
- moves a pair's extra floor pages into one page, after stamping each message with the level it was held to (one that
  can't be read counts as Ask);
- deletes the old side rows and the `conversation.*` and `group.chat.turns.*` keys that rounds replace;
- leaves older messages without a round, above the first divider.

## What goes

- the refusal of `send_message` to a bot in a group (`work::tools::acting_as`)
- the 60-turn rollover of a group chat's session (`chats::MAX_TURNS`)
- three late room turns per message (`rooms::MAX_LATE_TURNS`)
- one answer each after a member speaks up, and dropping reports and follow-ups when the user writes
- refusing a changed conclusion, and waking a home for every conclusion
- a thread's fork may only answer
- the 2,000-character clip of a bot's message

## Decisions it replaces

In [conversations](../features/conversations.md), until each part is built the page there stays true:

| Decided there | Becomes |
|---|---|
| A conclusion wakes its home, like a report ([conclusions](../features/conversations.md#conclusions)) | The fork decides; without `now` it waits quietly |
| One submission per turn, handed on only at settlement | May be replaced; `now` goes at once |
| The asker's own chat or thread reads the reply | The asker's fork reads it |
| A pending request, turn, card or **outstanding work** keeps an exchange open ([one history](../features/conversations.md#one-history-a-new-fork-after-settlement)) | Work keeps it open only while someone waits on it |
| A new exchange reads only lines after the boundary | It reads the newest 24, across rounds |
| One row per pair **and floor** ([data model](../features/conversations.md#data-model)) | One page per set of participants; the level is the round's |
| Ordinary rooms stay apart: @-mentions, 60-turn sessions, no conclusions | Rooms use rounds, `send_message` and conclusions |
| `MAX_LATE_TURNS`, `MAX_TURNS` stay ([round limits](../features/conversations.md#round-limits)) | Gone. The ten-minute wait stays |

It also replaces how a group picks who answers and how members reach each other in
[groups and replies](../features/groups-and-replies.md). An outside party's words to a thread it started go through the
thread's fork as well, which changes what the one-tool branch does.

## Pull requests

| # | Builds | Done when |
|---|---|---|
| 1 | Rounds for two-sided pages: the table, a fork per round, settlement, the shared excerpt, levels per round, the page said once, the upgrade, the real-agent test tool | Parallel rounds, a three-way cycle, follow-up questions, every restart point and the upgrade are tested; the old boundary code is gone |
| 2 | Conclusions by the fork: `now`, replacing, quiet cards, the host's fallbacks, answers to a chat's question read by its fork. Card and dot on every client | No bot's answer enters a chat directly |
| 3 | Threads: tasks, questions, corrections, reports, siblings, outside parties, routine runs. One mechanism replaces `ask_chat` and `thread_reply` | Nothing but a task's words is written into a thread by an agent |
| 4 | Several recipients, shared pages, one wake per question, `search_history` of the page. Capsule, round divider and steps on every client | Every recipient's state is right, partial failures included |
| 5 | Groups on the same mechanism, conclusions from groups, one member answering first, no @ between bots, the limits above removed. Every client | The relay code only rooms used is gone; the user's own limits still hold |
| 6 | Prompts tuned with real agents, the user manual, the website and its demo, dashboards, the version and store notes | The real-agent criteria hold |

Each carries its own tests, docs and events, and leaves `dev` working.

## Analytics

New: `round_opened`, `round_settled` (replaces `conversation_settled`), `conclusion_delivered` (`quiet`, `now`, `failed`,
`unreported`, `awaited`), `stray_mention` (a bot wrote @member and didn't message it), `group_answered` (how the first
member was picked, how many passed, how many answered). `message_routed` gains the number of recipients,
`conclusion_submitted` gains `now` and whether it replaced one. `conclusion_lost` counts only real losses.
`group_message_bot_refused` goes. `main_chat_held` stays at zero.

## Real-agent tests

Stand-in agents test delivery, restarts and levels. Whether a model follows the guidance needs a real one: the agents
already installed on the maintainer's computer, in a sandbox, 20 runs each on Claude Code and Codex.

| Checked | Passes at |
|---|---|
| Writes @ without messaging | At most 1 of 40, and no work stalls |
| Messages a member by the address it was given | At least 38 of 40 without `list_bots`, never the wrong one |
| Five tasks: only the last wakes the chat | At least 18 of 20 exactly once; the cards are there in the rest |
| Wrong direction found halfway | `now` in at least 18 of 20 |
| A correction reaches the thread | 20 of 20 with `now`, at least 18 of 20 without |
| Loops | No run past 12 turns without the user |
| One member answers first | One answer to a simple question in at least 18 of 20; "thanks" wakes at most 2 members |
| A group's decision goes home | At least 18 of 20; small talk at most 2 of 20 |
| Usage | Within 25% of the estimate below |

A miss changes the prompt first. After two tries the numbers go to the maintainer; no hard limit is added instead.

## Usage estimate

Not measured. It assumes a 100k-token chat, a 130k-token thread and a cache hit every time, in tokens of plain input.

| Case | Today | After |
|---|---|---|
| One plain task | 2 turns, 36k | the same |
| A task with two questions and a correction | 4 turns, 61k | 7 turns, 148k |
| One question to a bot | 2 turns | 3 turns |
| Three members, nobody named | 50k | 17k when one answers, 46k with one more and a wrap-up, 63k with both |

If a thread's questions cost too much in practice, the fallback is that a thread reads the answer to its own question
itself.

## Risks

| Risk | Seen by | Answer |
|---|---|---|
| All work done and nobody tells the user | Share of `unreported`, wake rate | The quiet card and its dot; then the prompt |
| A correction comes one fork turn later | Time from sent to read | Stop, or typing in the thread |
| More usage | Turns per user message against the baseline | The fallback above |
| Processes and session files per round | Measured in the first pull request | Stop a round's agents when it settles; delete their sessions where the agent can |
| A round that never settles | Open rounds with nobody left to speak: zero | Worked out again at host start |
| The upgrade loosens a level | Upgrade test compares every message | Unknown counts as Ask |

Not known yet: whether every agent can fork a session in the middle of a turn. One that can't starts a new session with
the newest messages and the opening words.
