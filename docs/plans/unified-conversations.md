# Unified conversations

**Status: approved 2026-12-22, not built.** This page is the plan. The feature docs describe what runs today, and each
part moves there in the pull request that builds it. All six pull requests ship together or not at all.

Every talk between agents becomes one kind of conversation: bot ⇄ bot, thread ⇄ thread, a bot ⇄ its thread, an outside
party ⇄ a bot or thread, and groups. A group is the same as the others, except that the user takes part.

## Words

| Term | Meaning |
|---|---|
| **home** | A bot's own chat with the user, or a thread's own session |
| **owner** | Who may speak to a home. The user owns every home. A thread is also owned by whoever started it: its bot (from its chat, a page or a routine), or the outside party. A bot's forks act for it |
| **fork** | A copy of a home that talks for it, for one round (today's side session) |
| **page** | What one set of participants said to each other over time. A group the user made is its own page, even when a page of the same bots exists |
| **round** | One talk on a page, from its first words until nobody has a turn left to take |
| **question** | Words that ask someone. It has one state: `waiting`, `answered`, `passed` (nothing to add) or `failed` |
| **record** | What a round leaves behind, its conclusions included |

## Five rules

1. **Who talks.** A home takes words only from its owner. Everyone else talks with its fork.
2. **Where.** One page for each set of participants, with one open round on it. Everyone on it reads the same.
3. **How others are reached.** `send_message` wakes whom it names. Each turn answers the question that started it.
4. **How results come back.** To where they were started. The fork there decides what its home hears and when, and a
   home always gets the outcome of what it started.
5. **What stays behind.** One record per round. A conclusion is part of it, so nothing is told twice.

Whatever differs is in [one list](#what-stays-different), each with its reason. Agents get guidance, not limits ([guide,
don't fence](../architecture/overview.md#guide-agents-dont-fence-them)).

## 1. Who talks

`now` means the same in every tool: **the home itself reads this at once.** Without it, words meet the fork.

| Words to a thread | Without `now`, from anyone | With `now`, from an owner |
|---|---|---|
| It works | Its fork answers, the thread goes on | It reads them at its next step |
| It ended or failed | A fork of its session answers, the work stays ended | It works again and reports again |
| It was stopped | A fork of its session answers | Refused: it stays stopped |
| It is a plan thread | Its fork answers | It reads them and plans on |

- A task that hasn't started has no session yet, so what an owner sends it goes into its brief, with or without `now`.
  Anyone else hears that it hasn't started.
- `now` from anyone but an owner is refused, as today. No bot owns another bot's chat, so it can't use `now` on one.
- The brief, a new brief and stop are the owner's too: `add_task`, and `steer_task` with `first`, `start` (today's
  `now`), `replace` and `stop`. An outside party has `thread_launch` and `thread_steer` for its own threads.
- Words with `now` are a message on the page like any other, marked as read by the thread itself.
- A correction sent without `now` reaches the fork, which judges whether its home must know.

**A task's title follows its work.** Today only the user can rename a thread, and a new brief keeps the old title.

- When an owner changes what a thread does, by typing there, with `now` or from an outside app, the thread renames
  itself if its title no longer fits. It uses `set_name`, which in a thread means its title (threads are refused it
  today). A small correction the title still covers changes nothing. This is guidance, with no rule in the host.
- `steer_task` `replace` takes a title with the brief, as `add_task` does.
- A name the user gave stays: neither the thread nor its bot can rename over it.
- The brief stays as it was handed out, with the owners' later words listed under it, as `recall_task` answers them. The
  apps show neither today beyond the thread's own transcript, and a task that hasn't started has no page at all. Every
  client gets them in the task's details.
- The list, the capsule, the page's header, the record and the report all read that one title. Today the report and a
  page's stored name keep a copy of it.

## 2. Where

- **One open round per page**, for two sides and for a group. New words, reports and late answers join it; on a closed
  page they open one. A fork is made when it first has a turn to take, afresh in each round.
- **It can't deadlock.** A fork that waits for an answer is idle, so a new question wakes it. Ada asks Bo, Bo asks Cy,
  Cy asks Ada, and Ada asks Bo again: that last question joins Ada and Bo's open round, Bo answers it, and the others
  resolve in turn. Today they would all wait, by the code: a turn's end answers every open question at once
  (`conversation::turn_ended`) and is held back while any is open.
- **One speaker at a time on a page.** The user's newest message goes first, then the others in order, each reading what
  is new. Other pages run at the same time.
- **A round settles when nobody has a turn left to take**, on this page or for a question asked from it. Work under way,
  a card for the user and a computer that is offline have no turn to take, so they hold no round.
- **A stricter message makes the rest of its round stricter**, on two sides as in a group. That is a cost: today a
  pair's direct talk is never lowered, since stricter words get a page of their own. Until the round settles, both sides
  ask the user before using tools. The next round starts from the rules again. It is rare: 1 of 34 pages on one
  computer.

## 3. How others are reached

- **One address for each participant**, the same in every tool: `bot:<id>`, `thread:<id>`, `group:<id>`. `list_bots`,
  `work_status`, the opening of a round and every record give them. A thread reaches its bot as `bot:<id>`, like any
  other; `coordinator` goes.
- `to` takes one or several. Whoever is on the page is asked there; the others on the page they share with the sender,
  where they answer in turn. The call returns each one's state.
- **A group is a recipient** for its members: from their own chat, a thread or a routine's run. It is a place, so
  `group:<id>` alone puts the words there and wakes nobody. `bot:<id>` beside it asks that member there, and the answers
  come to the sender's fork in the group.
- Whoever asked gets one turn, once there is nothing left to wait for in that round.
- **What the user types on any page** wakes whom it names; `@all` wakes everyone. Naming nobody, it wakes one member:
  the last that answered there, or the first in the list. When that one passes or fails, the next one takes it, and when
  all passed the page says so in one quiet line. A reaction counts as an answer. Bots don't use @ any more.

## 4. How results come back

| What comes back | Who reads it |
|---|---|
| An answer, also a late one | The asker's fork, on the page it asked from |
| A report of finished work | The fork of whoever handed it out, on the page it was handed out from. For a home's work that is the page with the thread |
| A follow-up, the user's answer to a card | Whoever set it: the fork on that page, or the home itself |
| What the watchdog saw | The fork that asked or handed out the work; in a talk the user opened, the user |

All of it takes one way in: it joins the open round, or opens one. Follow-ups and cards (`follow_up`,
`request_decision`) work on every page, not only in chats. A card also shows in the bot's chat, as a thread's does
today.

**Longer work.** When the turn that answers a question starts something for it, the question stays `waiting`. If that is
a question to someone else, whoever asked waits along. If it is a task, a card or a follow-up, nobody has a turn left:
whoever asked gets one with what was said so far ("under way"), and the round settles. What comes back opens a round,
the fork answers there, and the answer goes to whoever asked. A computer that is offline works the same. A thread's task
isn't over while a question of its own is waiting: if "under way" closed the question, the thread would end and report
before its answer came.

**What the home hears:**

- A conclusion goes home as soon as the fork submits it. The home reads it at its next turn of any kind, or at once with
  `now`. Another call is another conclusion.
- The outcome of what a home started always reaches it, in the original words when its fork submitted nothing. A thread
  that waits for it goes on with it right away.
- Of a talk someone else opened it gets the record, with whatever its fork submitted.
- A conclusion doesn't reopen ended work: the thread reads it when an owner has it go on.

## 5. What stays behind

One record per round: the page's address, who took part, the topic, the state of what was asked (for a report, of the
work: done, failed or stopped), the conclusions, and how many messages came after the reader's own last words. It is the
same record in four places:

| Place | Shows |
|---|---|
| A chat or a thread | One capsule per round, with who, the topic, the state and the level. No conclusion text; tapping it opens the page there. It moves to the newest spot when a conclusion or an outcome arrives; anything else updates it in place |
| The page | The divider of the round, and the conclusion where it was submitted |
| The next round's opening | The last five records, so an old decision isn't known to some members only |
| A home's next turn | The records it hasn't read, with their conclusions. Never a conclusion and a second line about the same round |

- A home reads a page with `search_history`, whose `where` takes what `to` takes. Only those on a page can read it,
  under the same level rules.
- Each turn of a home opens with one list of what is going on: its tasks and its open talks. `work_status` returns the
  same list.
- A conclusion, or the outcome of what the chat started, makes the chat unread (the dot) and never pushes by itself.
  Rounds that brought neither light nothing, and their capsules fold into one line.

## Stop, the watchdog and a restart

The same for a talk and for a task:

- **Stop** ends the running turn and what waits. Questions that hung on it fail with "stopped", and whoever asked hears
  so. Stopping a talk doesn't stop work handed out in it.
- **The watchdog** looks at every running turn, a fork's too, for the same signs. What it sees is a line on the page,
  not a turn in the chat.
- **After a restart** what hadn't started is sent again. A turn that was cut off goes on once, told of the restart, and
  fails the second time. Today that holds for tasks only: a request that was running fails, and a thread's question is
  lost.

## What stays different

| Difference | Reason |
|---|---|
| Whoever isn't allowed a message sees only that it is there; a fork runs at the strictest of the rules, the opener's level and what it read | Security |
| What a home reads of a stricter round has no topic, and its conclusions come framed. The user sees both. A bot's chat is never held | Security |
| Stricter words don't go into the brief of a task that hasn't started | Security: the whole thread would read them unheld |
| An outside party, and a bot on another computer, each have a page of their own with whoever asks them | Data isolation: the user's rules are per pair |
| A thread an outside app started can't reach its bot's groups | Data isolation: the user let the app talk to that bot, not to the group |
| Stopped work stays stopped. A name the user gave stays. The brakes in Limits hold. A routine is retried as the user set it | The user's choice |
| A routine's result is shown in the chat as it is | The user's choice: they asked for that message |
| Naming nobody, the user still wakes one member; a bot wakes nobody | The user's choice: they are never left without an answer |
| A group's record lights no dot | The user's choice: they read it there |
| Letters and outside parties keep `replyTo` | Physical limit: their answer comes from another system |
| A home is woken with the original words when its fork failed | Physical limit: nobody was left to judge |
| A turn longer than ten minutes lets the next one speak; it isn't stopped | Physical limit: an agent can hang |
| An agent that can't fork starts a new session with the newest messages | Physical limit |
| A thread can't hand out work | A recommendation, not security: one list of work per bot, and reports one level deep |

Members of a group stay bots of one computer. That isn't part of this plan.

## Before it starts

1. The one-tool change (`send_message` for bots, threads and outside parties, branch `codync/message-bot-send-message`)
   is merged. This plan uses its names.
2. 2.65.0 is released. This ships as 2.66.0, and no release is cut from `dev` between the first and the last pull
   request.
3. The user approved a mockup of every client. No product code before that.
4. The [numbers still missing](#usage) are measured on the current version.

## Forks, prompts and the cache

- A fork copies its home's instructions, tools and history to the byte
  ([append-only](../architecture/prompt-format.md#append-only)). Everything about the round comes after.
- On entering a round it hears once: what the page is, its participants with their addresses, the guidance below, the
  last five records, and the newest 24 messages with how many were left out. Tool steps aren't among them.
- Each later turn carries only what is new. A member who joined or left, or a changed name, description or About, is one
  added line. The round keeps what each fork was last told, written once it was sent.
- After a compaction all of it is said again from the current state, as the fork note is (`fork_note_due`). This has to
  cover agents that can't fork too: today the note is only for sessions that really are forks.
- Messages of the round are shown whole. The 2,000-character clip goes; an older excerpt that is shortened says so.

One text for every page (a draft, tuned with real agents):

```text
You are a copy of your own chat (or thread), here to talk for it. Everyone in this conversation reads the same messages.
To bring someone in, call send_message with their address, one or several; nothing else you write wakes anyone. When
everyone you asked has answered or failed, you get one turn with all of it.
Answer what you were asked. If that takes longer work, hand it out and say it is under way: what comes back reaches you
here, and your answer then goes to whoever asked.
Your own chat hears only what you hand it with report_conclusion: one call for each thing it should know, as soon as you
know it. now: true makes it read that at once; leave it out when it can wait. When work your chat handed out is done,
work_status shows whether it was the last piece, which is usually worth now.
Ask only what you need, and reply "(pass)" when you have nothing to add.
```

## Tools and wire

| Item | Change |
|---|---|
| `send_message` | `to` takes one or several addresses and answers with each one's state. `now` as in [rule 1](#1-who-talks). `intent` and `coordinator` go; `replyTo` stays for letters and outside parties |
| `steer_task` | `now` becomes `start`; `replace` takes a title |
| `set_name` | In a thread, its title |
| `report_conclusion` | Takes `now`, works on every page, may be called again |
| `follow_up`, `request_decision` | Work on every page |
| `search_history` | `where`: `here`, or what `to` takes |
| `work_status`, `list_bots` | Tasks and open talks in one list; every row has its address, and the bot's groups are listed |
| Messages | `data.round {id, n}`; `data.request.to` is a list with a state each; `data.readBy: "home"` for words with `now` |
| Page row | `conversation.rounds`: the open and recent records |
| Work row | `titleBy: "user"` when the user named it. A new method answers a task's brief and the owners' later words |

The one set of states replaces the request statuses, the question outcomes and the capsule's own words, in the tools and
on every client. `minApp` and `minHost` rise with the release ([compatibility](../reference/compatibility.md)); there is
no compatibility layer. Letters between computers keep their format.

## Data and upgrade

Two tables. `rounds`: page, number, opener, level, state, topic, conclusions, and per participant what it read and was
told. `questions`: who asked, from which round, whom, the state with its reason, and the question the asking turn was
itself answering. A task, card or follow-up keeps the question it was started for. The upgrade:

- turns waiting conclusions into records, still waking;
- lets requests under way end or be sent again by today's restart rules;
- moves a pair's extra floor pages into one page, after stamping each message with the level it was held to (one that
  can't be read counts as Ask);
- deletes the old side rows and the `conversation.*` and `group.chat.turns.*` keys that rounds replace;
- leaves older messages without a round, above the first divider.

## What goes

- **Four ways to ask or answer a thread**: `ask_chat`, `thread_reply`, `peer` and `query_thread`, and the rule that a
  thread's fork may only answer
- **Conclusions waiting for the round to settle**: the drafts, replacing one, refusing a changed one, and waking a home
  for every one
- **A question holding a round open** until the work behind it is done (`conversation::busy`)
- **A page per floor**
- **Rooms' own path**: the 60-turn rollover (`chats::MAX_TURNS`), three late turns (`rooms::MAX_LATE_TURNS`), one answer
  each after a member speaks up, dropping reports and follow-ups when the user writes, and refusing `send_message` to a
  bot in a group (`work::tools::acting_as`)
- **Refusing** follow-ups and cards outside a chat
- **The watchdog's turn in a chat**, and a restart that loses questions

## Decisions it replaces

In [conversations](../features/conversations.md), until each part is built the page there stays true:

| Decided there | Becomes |
|---|---|
| A conclusion wakes its home, like a report ([conclusions](../features/conversations.md#conclusions)) | The fork decides; without `now` it waits quietly |
| One submission per turn, handed on only at settlement | Each goes home at once |
| The asker's own chat or thread reads the reply | The asker's fork reads it |
| A pending request, turn, card or **outstanding work** keeps an exchange open ([one history](../features/conversations.md#one-history-a-new-fork-after-settlement)) | Only a turn left to take does |
| A new exchange reads only lines after the boundary | It reads the last five records and the newest 24 messages |
| One row per pair **and floor** ([data model](../features/conversations.md#data-model)) | One page per set of participants; the level is the round's |
| Ordinary rooms stay apart: @-mentions, 60-turn sessions, no conclusions | The same path as every page |
| `MAX_LATE_TURNS`, `MAX_TURNS` stay ([round limits](../features/conversations.md#round-limits)) | Gone. The ten-minute wait stays |

It also replaces how a group picks who answers and how members reach each other in [groups and
replies](../features/groups-and-replies.md), and how a thread is told and asked in [talking to a
thread](../features/work.md#talking-to-a-thread).

## Pull requests

| # | Builds | Done when |
|---|---|---|
| 1 | **Rounds** for two bots: one open round per page, questions with their state, the level on the round, the opening, Stop, watchdog and restart, the upgrade, the real-agent test tool | The cycle above resolves, every restart point and the upgrade are tested, the old boundary code is gone |
| 2 | **Records**: conclusions at once, the original words, the home's list, reading a page by its address. The capsule, the divider and the page's conclusion on every client | No bot's answer enters a chat directly, and no client draws a round twice |
| 3 | **Words to a thread**: talk with its fork, `now` for its owner, `start`, the brief of a task that waits; siblings, outside parties and the cloud connector. Titles that follow the work, and the brief with later words on every client | A thread's own session holds only its owners' words and its fork's conclusions; no client shows an old title |
| 4 | **What comes back**: reports, a thread's questions, late answers, follow-ups, cards and the watchdog on one way in | `ask_chat`, `thread_reply` and `peer` are gone |
| 5 | **Several recipients and groups**: lists in `to`, `group:<id>`, who answers the user, no @ between bots. Every client | The code only rooms used is gone; the user's own limits still hold |
| 6 | Prompts tuned with real agents, the user manual, the website and its demo, dashboards, the version and store notes | The real-agent criteria hold |

Each carries its own tests, docs and events, and leaves `dev` working.

## Analytics

New: `round_opened`, `round_settled` (replaces `conversation_settled`), `question_ended` (its state, whether it went
through "under way"), `record_delivered` (`quiet`, `now`, `original`, `failed`), `stray_mention` (a bot wrote @member
and didn't message it), `group_answered` (how the first member was picked, how many passed, how many answered).
`message_routed` gains the number of recipients and `now`, `conclusion_submitted` gains `now`, `thread_renamed` gains
who did it. `conclusion_lost` counts only real losses. `chat_asked`, `chat_answered` and `group_message_bot_refused` go.
`main_chat_held` stays at zero.

## Real-agent tests

Stand-in agents test delivery, restarts and levels. Whether a model follows the guidance needs a real one: the agents
already installed on the maintainer's computer, in a sandbox, 20 runs each on Claude Code and Codex.

| Checked | Passes at |
|---|---|
| Writes @ without messaging | At most 1 of 40, and no work stalls |
| Messages a member by the address it was given | At least 38 of 40 without `list_bots`, never the wrong one |
| Five tasks: only the last wakes the chat | At least 18 of 20 exactly once; the records are there in the rest |
| Wrong direction found halfway | `now` in at least 18 of 20 |
| A chat corrects its thread | With `now` in at least 18 of 20, and the thread follows it in all of those |
| The same correction sent without `now` | The fork hands it to the thread with `now` in at least 18 of 20 |
| A plain question to a working thread | Without `now` in at least 18 of 20 |
| An owner changes what the work is | The thread renames itself in at least 18 of 20; a small correction leaves the title in at least 18 of 20 |
| "Under way", then the answer | The real answer reaches whoever asked in at least 19 of 20 |
| Loops | No run past 12 turns without the user |
| One member answers first | One answer to a simple question in at least 18 of 20; "thanks" wakes at most 2 members |
| A group's decision goes home | At least 18 of 20; small talk at most 2 of 20 |
| Usage | Within 25% of the estimate below |

A miss changes the prompt first. After two tries the numbers go to the maintainer; no hard limit is added instead.

## Usage

**Measured** on one computer (Claude Code on a subscription, 2026-12-20 to 22), from what is already stored there: the
`turn usage` lines of `host.log` name each fork's session, and its own model calls are the ones whose request id is in
no other transcript. Costs are in tokens of plain input: 0.1 for what is read from the cache, 2 for what is written for
an hour, output not counted.

| | |
|---|---|
| Forks of a chat | 19, all within ten minutes of the chat's last turn |
| First call read from the cache | 95% to 99% of it, about 3k tokens written |
| Size of the chat | 82k to 371k, median 231k. The first estimate assumed 100k |
| Calls in a fork's round | Median 3, at most 11 |
| **A fork's whole round** | **Median 96k**, mean 133k |

**A chat that has been quiet for an hour** has lost its cache. That was so for 10% of the 433 tasks that ended since
October, and for 11 of the last three days' 52. A chat over 100k is condensed while it rests ([compact while
idle](cold-rebase.md#compact-while-idle), on by default), to about 78k (median of 12 condensations), so by calculation a
fork of it costs about 150k. One that wasn't condensed costs about 600k. Any turn of that chat pays this, a fork's or
its own.

With each turn at the measured 96k (a thread's session is about as large, 237k at the end of the median one):

| Case | Today | After |
|---|---|---|
| One plain task | 2 turns, 190k | 2 turns, or 1 when nothing has to be said |
| A task with two questions and a correction | 4 turns, 380k | 6 turns, 580k: a question's answer is read by the thread's fork first; a correction with `now` costs no turn |
| One question to a bot | 2 turns, 190k | 3 turns, 290k |
| Three members, nobody named | 3 turns | 1 when one answers, 3 with one more and a wrap-up |

**Missing until measured**, in a sandbox before the first pull request: a chat quiet for 70 minutes, condensed and not;
forks of a thread; Codex; and whether the chat's own turn reads back what a cold fork wrote. If questions cost too much,
the prompt changes (more in the brief, fewer questions), not the path.

## Risks

| Risk | Seen by | Answer |
|---|---|---|
| All work done and nobody tells the user | Share of `original`, wake rate | The capsule and its dot; then the prompt |
| A correction is sent without `now` | Time from sent to read | The fork's judgement; then the prompt |
| A home gets "under way" and never the answer | Questions `waiting` with nothing running for them: zero | Worked out again at host start and on the watchdog's beat |
| A long round's forks know their home only as it was | Age of a round's forks | Rounds end sooner now: work, cards and offline computers hold none |
| More usage | Turns per user message against the numbers above | The prompt |
| Processes and session files per round | Measured in the first pull request | Stop a round's agents when it settles; delete their sessions where the agent can |
| The upgrade loosens a level | Upgrade test compares every message | Unknown counts as Ask |

Not known yet: whether every agent can fork a session in the middle of a turn. One that can't starts a new session with
the newest messages and the opening words.
