# Unified conversations

**Status: approved 2026-12-22, with the go-ahead to build all of it.** The first of its six pull requests,
[rounds](#1-rounds), is built. The other five aren't yet. This page is the plan. The feature docs describe what runs
today, and each part moves there in the pull request that builds it. All six ship together or not at all.

Every talk between agents becomes one kind of conversation: bot ⇄ bot, thread ⇄ thread, a bot ⇄ its thread, an outside
party ⇄ a bot or thread, and groups. A group is the same as the others, except that the user takes part.

## Words

| Term | Meaning |
|---|---|
| **home** | A bot's own chat with the user, or a thread's own session |
| **owner** | Who may change and steer a task: the user, its bot, and the outside party that started it. A bot's forks act for it. A thread the user started is theirs alone |
| **fork** | A copy of a home that talks for it, for one round (today's side session) |
| **page** | What one set of participants said to each other over time. A group the user made is its own page, even when a page of the same bots exists |
| **round** | One talk on a page, from its first words until nobody has a turn left to take |
| **question** | Words that ask someone. It has one state: `waiting`, `answered`, `passed` (nothing to add) or `failed` |
| **record** | What a round leaves behind, its conclusions included |

## Five rules

1. **Who talks.** Only the user speaks to a home. Everyone else talks with its fork, and a thread's work changes
   through its task.
2. **Where.** One page for each set of participants, with one open round on it. Everyone on it reads the same.
3. **How others are reached.** `send_message` wakes whom it names. Each turn answers the question that started it.
4. **How results come back.** To where they were started. The fork there decides what its home hears and when. Whoever
   opened a talk always gets its outcome, and one matter reaches a home one way.
5. **What stays behind.** One record per round. A conclusion is part of it, so nothing is told twice.

Whatever differs is in [one list](#what-stays-different), each with its reason. Agents get guidance, not limits ([guide,
don't fence](../architecture/overview.md#guide-agents-dont-fence-them)).

## 1. Who talks

`send_message` always reaches a fork, whoever sends it and whoever it is for. So besides what the user types there, a
thread's home reads only its work and what its own forks bring home. (The host's own notes stay, such as one that two
threads work in the same files.)

**Work has three tools**, for the task's owner:

| Tool | For |
|---|---|
| `add_task` | New work |
| `update_task {task, text, title?}` | New words for work that exists |
| `steer_task` | When it runs: `first`, `start` (today's `now`) or `stop`. It takes no words, so `replace` and `brief` go |

What the new words do depends on the task alone:

| The task | Its new words |
|---|---|
| Waits | Become part of its brief |
| Works | Are read at its thread's next step, and it goes on in the same session. An agent that takes no words in the middle of a turn stops for them and goes on, as with today's `now` |
| Ended or failed, or its bot stopped it | Have the same thread take up the work again when there is room, and report again |
| Was stopped by the user | Are refused, with the reason |

- An outside party has the same three for the threads it started: `thread_launch`, `thread_update` and `thread_steer`.
- A plan thread takes new words too, and plans on. A routine's run takes them while it runs, and isn't taken up again
  once it ended: its next run is.
- When a later task has gone on in the ended one's thread, the words go to that one, since it is the same session. The
  answer says so.
- Two tasks become one with `update_task` on one and `stop` on the other. Nothing merges them, and what the stopped one
  had half done isn't moved. A task that waited for the stopped one starts on its own, as today.

**How a change goes.** By default it is talked through first. The chat asks the thread with `send_message`, and the
forks talk while the thread keeps working: how far the work is, what the change would touch. The chat's fork brings the
conclusion home, and the chat decides, or asks the user where it is theirs to decide. Then it calls `update_task` once,
with the whole change.

- **Why not at once.** Words that drop into a working thread break its rhythm and can pull it off its task. Half-thought
  pieces, and the corrections to them, stay in its context for the rest of the session. The talk itself stays out of
  both homes, and the chat knows how far the work is before it writes, so the thread gets one better prompt.
- **How its words are written.** The thread reads them in the middle of its work. So they say what changes, what stays
  as it was, and what to finish first.
- **The price** is the forks' turns for every change, about what one question to a bot costs ([usage](#usage)).
- **Straight into `update_task`** goes a change that one sentence makes clear, or one that has to stop or turn the work
  right away. So does a change to a task that hasn't started: there is no session to ask yet.
- **It is the same the other way.** A thread's report is read by the chat's fork first, which hands the chat what it
  needs and says where the original is ([how results come back](#4-how-results-come-back)).

This is guidance, with no rule in the host. A fork may call `update_task` itself when its chat, or the user on that
page, had already decided the change, as with `add_task`. A change that was only talked about isn't lost: the thread's
fork answers that it has to come as the task, and has its bot put it there when the user was the one who asked.

**A task's title follows its work.** Today only the user can rename a thread, and a new brief keeps the old title.

- `update_task` takes a title for when the old one no longer fits. When the user changes the work by typing in the
  thread, the thread renames itself with `set_name`, which in a thread means its title (threads are refused it today). A
  small correction the title still covers changes nothing. This is guidance, with no rule in the host.
- A name the user gave stays: neither the thread nor its bot can rename over it.
- The task stays one row in the list. Its brief stays as it was handed out, with the later words listed under it, who
  said them and when. Every client shows both in the task's details. The apps show neither today beyond the thread's own
  transcript, and a task that hasn't started has no page at all.
- The list, the capsule, the page's header, the record and the report all read that one title. Today the report and a
  page's stored name keep a copy of it.

## 2. Where

Built for every page of two sides ([rounds](../features/conversations.md#rounds)). Groups follow in
[5](#5-several-recipients-and-groups).

- **One open round per page**, for two sides and for a group. New words, reports and late answers join it; on a closed
  page they open one. A fork is made when it first has a turn to take, afresh in each round.
- **It can't deadlock.** A fork that waits for an answer is idle, so a new question wakes it. Ada asks Bo, Bo asks Cy,
  Cy asks Ada, and Ada asks Bo again: that last question joins Ada and Bo's open round, Bo answers it, and the others
  resolve in turn. Before rounds they would all have waited: a turn's end answered every open question at once, and was
  held back while any was open.
- **One speaker at a time on a page.** The user's newest message goes first, then the others in order, each reading what
  is new. Other pages run at the same time.
- **A round settles when nobody has a turn left to take**, on this page or for a question asked from it. Work under way,
  a card for the user and a computer that is offline have no turn to take, so they hold no round.
- **A stricter message makes the rest of its round stricter**, on two sides as in a group. That is a cost: before, a
  pair's direct talk was never lowered, since stricter words got a page of their own. Until the round settles, both
  sides ask the user before using tools. The next round starts from the rules again. It is rare: 1 of 34 pages on one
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
| A report of finished work | The fork of whoever handed it out or updated it, on the page that was done from. For a home's work that is the page with the thread |
| A follow-up, the user's answer to a card | Whoever set it: the fork on that page, or the home itself |
| What the watchdog saw | The fork that asked or handed out the work; in a talk the user opened, the user |

All of it takes one way in: it joins the open round, or opens one. Follow-ups and cards (`follow_up`,
`request_decision`) work on every page, not only in chats. A card also shows in the bot's chat, as a thread's does
today.

**Longer work.** When the turn that answers a question starts or updates something for it, the question stays
`waiting`. If that is a question to someone else, whoever asked waits along. If it is a task, a card or a follow-up,
nobody has a turn left: whoever asked gets one with what was said so far ("under way"), and the round settles. What
comes back opens a round, the fork answers there, and the answer goes to whoever asked. A computer that is offline works
the same. A thread's task isn't over while a question of its own is waiting: if "under way" closed the question, the
thread would end and report before its answer came.

**Nothing waits for itself.** Now that a question can wait for work, two circles have to be cut:

- A thread asked, and what its question starts or updates is its own task, or one that follows it. That work can't end
  first, so the question doesn't wait for it. What was said is the answer, and an update of the task that asked is the
  answer by itself.
- A thread that waits for an answer keeps one of the bot's places today (`maxThreads`). With one place, the work it
  waits for could never start. So it gives the place up while it only waits, and is first in line once the answer is
  there.

**One matter reaches a home one way.** A conclusion is something to know. `update_task` is something to do. So a
thread's fork takes home no change to its work: that comes as the task, once it is decided. Otherwise the thread would
hear it twice, and the first time before its chat, or the user, had decided.

**The outcome goes to whoever opened the talk**, in the original words when its fork submitted nothing. The other side
submits only what its home needs and won't get otherwise:

| Talk | Who takes what home |
|---|---|
| A chat asks its thread | The chat gets the conclusion. The thread gets an update at most |
| A thread asks its chat | The thread gets the answer as its conclusion or, when the work itself changes, as an update. Never both |
| A report | The chat that handed out the work |
| Two bots, or two threads | Whoever asked gets the conclusion. The other takes home only what it needs to know |

What a fork submits is guidance. The host only makes sure that the outcome arrives, and when:

- A conclusion goes home as soon as the fork submits it. The home reads it at its next turn of any kind, or at once with
  `now`, which only `report_conclusion` has. Another call is another conclusion.
- One drawn from a report says where the original is: the thread's address, whose page the home reads with
  `search_history`. The home never gets the whole report, and this is how it looks up a detail.
- A thread that waits for an outcome goes on with it right away.
- A conclusion doesn't take up ended work again: the thread reads it the next time it works.

## 5. What stays behind

One record per round: the page's address, who took part, the topic, the state of what was asked (for a report, of the
work: done, failed or stopped), the conclusions, and how many messages came after the reader's own last words. It is the
same record in four places:

| Place | Shows |
|---|---|
| A chat or a thread | One capsule per round, with who, the topic, the state and the level. No conclusion text; tapping it opens the page there. It moves to the newest spot when a conclusion or an outcome arrives; anything else updates it in place |
| The page | The divider of the round, and the conclusion where it was submitted |
| The next round's opening | The last five records, so an old decision isn't known to some members only |
| The next thing a home reads | The records it hasn't read, with their conclusions. Never a conclusion and a second line about the same round |

- A record never arrives on its own: it comes with the next thing its home reads. An update that follows from a talk
  brings that talk's record along, so the two are one item.
- A home reads a page with `search_history`, whose `where` takes what `to` takes. Only those on a page can read it,
  under the same level rules.
- Each turn of a home opens with one list of what is going on: its tasks and its open talks. `work_status` returns the
  same list.
- A conclusion, or the outcome of what the chat started, makes the chat unread (the dot) and never pushes by itself.
  Rounds that brought neither light nothing, and their capsules fold into one line.

## How it looks

Decided 2026-12-22, the same on every client:

- **The capsule stands alone.** It shows who, the topic and the state, and no text of the conclusion. Tapping it opens the
  page at that round.
- **Allow is never written out.** It is the normal level: the capsule, a page's title and a card name only Auto and Ask,
  which mean something is held back. Where a level is chosen, in settings, all of them stay.
- **Up to three names fit in one capsule**, each with its own state. From four on it shows a count, such as 3/4. On a
  phone three are faces only, so the topic keeps its room.
- **An outcome that comes later moves its capsule** to the newest spot. No second one appears.
- **Handed-out work has one capsule**, from its start: the title and how the work stands. Its report moves that capsule
  instead of adding one, and tapping it opens the page with the thread. A talk with the thread meanwhile has a capsule
  of its own.
- **Rounds that brought neither a conclusion nor an outcome fold into one line.**
- **The steps between two messages of a page or a group fold into one line** that opens in place.
- **Recipients stand beside the sender's name** on a page and in a group, with the time after them.

## Stop, the watchdog and a restart

The same for a talk and for a task:

- **Stop** ends the running turn and what waits. Questions that hung on it fail with "stopped", and whoever asked hears
  so. Stopping a talk doesn't stop work handed out in it.
- **The watchdog** looks at every running turn, a fork's too, for the same signs. What it sees is a line on the page,
  not a turn in the chat.
- **After a restart** what hadn't started is sent again. A turn that was cut off goes on once, told of the restart, and
  fails the second time. That holds for tasks and for every page of two sides now. A group's turns follow in
  [5](#5-several-recipients-and-groups).

## What stays different

| Difference | Reason |
|---|---|
| Whoever isn't allowed a message sees only that it is there; a fork runs at the strictest of the rules, the opener's level and what it read | Security |
| What a home reads of a stricter round has no topic, and its conclusions come framed. The user sees both. A bot's chat is never held | Security |
| Stricter words never become work: a fork held to a level can't hand out, update or steer it, or set a follow-up, as today | Security: it would run later without that level |
| An outside party, and a bot on another computer, each have a page of their own with whoever asks them | Data isolation: the user's rules are per pair |
| A thread an outside app started can't reach its bot's groups | Data isolation: the user let the app talk to that bot, not to the group |
| What the user stopped, only the user takes up again. A name the user gave stays. The brakes in Limits hold. A routine is retried as the user set it | The user's choice |
| A routine's result is shown in the chat as it is | The user's choice: they asked for that message |
| A thread the user started can be asked by its bot, but not changed or stopped | The user's choice: it is theirs |
| Naming nobody, the user still wakes one member; a bot wakes nobody | The user's choice: they are never left without an answer |
| A group's record lights no dot | The user's choice: they read it there |
| Letters and outside parties keep `replyTo` | Physical limit: their answer comes from another system |
| A home is woken with the original words when its fork failed | Physical limit: nobody was left to judge |
| A turn longer than ten minutes lets the next one speak; it isn't stopped | Physical limit: an agent can hang |
| An agent that can't fork starts a new session with the newest messages | Physical limit |
| A task that hasn't started can't be asked, and one whose session is gone can't be taken up again. Both answers say so | Physical limit: there is no session |
| A thread can't hand out work | A recommendation, not security: one list of work per bot, and reports one level deep |

Members of a group stay bots of one computer. That isn't part of this plan.

## Before it starts

1. The one-tool change (`send_message` for bots, threads and outside parties, branch `codync/message-bot-send-message`)
   is merged. This plan uses its names, and takes `now` and `intent` out of `send_message` again.
2. 2.65.0 is released. This ships as 2.66.0, and no release is cut from `dev` between the first and the last pull
   request.
3. The [numbers still missing](#usage) are measured on the current version.

Work on the first pull request can start on a branch before that. It merges once all three hold. There is a mockup of
every client, and the user adjusts the look on the built apps, so no further design round comes first.

## Forks, prompts and the cache

- A fork copies its home's instructions, tools and history to the byte
  ([append-only](../architecture/prompt-format.md#append-only)). Everything about the round comes after.
- On entering a round it hears once: what the page is, its participants with their addresses, the guidance below, the
  last five records, and the newest 24 messages with how many were left out. Tool steps aren't among them.
- Each later turn carries only what is new. A member who joined or left, or a changed name, description or About, is one
  added line. The round keeps what each fork was last told, written once it was sent.
- After a compaction, or in a new session after its own was lost, all of it is said again from the current state, also
  to an agent that can't fork.
- Messages of the round are shown whole. The 2,000-character clip goes; an older excerpt that is shortened says so.

One text for every page (a draft, tuned with real agents). Until the tools it names are there, a fork reads the texts in
`chat/rounds/opening.rs`, which say the same for the tools of now:

```text
You are a copy of your own chat (or thread), here to talk for it. Everyone in this conversation reads the same messages.
To bring someone in, call send_message with their address, one or several; nothing else you write wakes anyone. When
everyone you asked has answered or failed, you get one turn with all of it.
Answer what you were asked. If that takes longer work, hand it out and say it is under way: what comes back reaches you
here, and your answer then goes to whoever asked.
Your own chat hears only what you hand it with report_conclusion: one call for each thing it should know, as soon as you
know it. now: true makes it read that at once; leave it out when it can wait. When work your chat handed out is done,
work_status shows whether it was the last piece, which is usually worth now. From a report, hand on what your chat needs
and say where the original is (thread:<id>), so it can look up a detail.
Whoever started this talk takes its outcome home. If that wasn't your side, hand yours only what it needs to know and
won't hear otherwise.
A change to a task is never a conclusion: it goes into the task with update_task, once it is decided, in one call that
says all of it. The thread reads it in the middle of its work, so say what changes, what stays, and what to finish
first. Unless one sentence does or it can't wait, first ask the thread how far it is and what the change would touch.
Call update_task yourself when your chat, or the user here, had decided the change; else take the question home. Asked
to change your own work, say how far it is and what the change would take: your bot puts it into your task once it is
decided. When the user asked you here, it is decided: have your bot do it.
Ask only what you need, and reply "(pass)" when you have nothing to add.
```

## Tools and wire

| Item | Change |
|---|---|
| `send_message` | Always a fork: `now`, `intent` and `coordinator` go. `to` takes one or several addresses and answers with each one's state. `replyTo` stays for letters and outside parties |
| `update_task` | New: `task`, `text`, `title`. For an outside party `thread_update`, in the cloud connector too |
| `steer_task` | `first`, `start` (today's `now`), `stop`. `replace` and `brief` go |
| `set_name` | In a thread, its title |
| `report_conclusion` | Takes `now`, the only tool that does. Works on every page, may be called again |
| `follow_up`, `request_decision` | Work on every page |
| `search_history` | `where`: `here`, or what `to` takes |
| `work_status`, `list_bots` | Tasks and open talks in one list; every row has its address, and the bot's groups are listed |
| Messages | `data.round {id, n}`; `data.request.to` is a list with a state each |
| Page row | `conversation.rounds`: the open and recent records |
| Work row | `titleBy: "user"` when the user named it, `stoppedBy` on a stopped one. A new method answers a task's brief and its later words |

The one set of states replaces the request statuses, the question outcomes and the capsule's own words, in the tools and
on every client. `minApp` and `minHost` rise with the release ([compatibility](../reference/compatibility.md)); there is
no compatibility layer. Letters between computers keep their format.

## Data and upgrade

**Built with rounds** (`store/rounds.rs`): two tables. `rounds`: page, number, opener, level, state, topic, conclusions,
and per participant what it read, was told and handed on, and the turn it is in. `questions`: who asked, from which
round, whom, the state with its reason, the question the asking turn was itself answering, and where the answer goes. A
task and a follow-up keep the page and the question they were started for.

**Still to come**: a card keeps the question it was set for, and a task every page and question it was updated for. A
task's later words become one list, each with who said it and when, and a stop keeps who made it: today there are two
lists without either (`notes`, `relayed`), and a stop doesn't say whose it was.

**The upgrade** (schema 22, `store/schema/into_rounds.rs`) is one transaction:

| What was there | Becomes |
|---|---|
| A page held to a floor | Each of its messages keeps that level itself: the stricter of its own and the page's. One that can't be read counts as Ask. The user's own words get none |
| Several pages of one pair | One: the page without a floor, else the oldest, takes the others in, in the order things were said. Whatever led to the page that went leads to it |
| A conclusion its home hasn't read | In the record of a settled round. It still wakes its home |
| What a side had ready but not settled | In an open round, which hands it home at the first start |
| A request that hadn't started | Asked again |
| One that had | Goes on where its turn still runs in its shim, or waits for the work handed out for it since. Any other ends as a restart ended it before, and whoever asked here hears so |
| The old side rows, and the keys that rounds replace | Deleted. A group's stay |
| Older messages | Without a round, above the first divider |

## What goes

- **Four ways to ask or answer a thread**: `ask_chat`, `thread_reply`, `peer` and `query_thread`, and the rule that a
  thread's fork may only answer
- **Words that go straight into a thread's session**: `now` and `intent` on `send_message`, `replace` on `steer_task`,
  and refusing new words while the user writes in that thread or while no thread is free
- **Conclusions waiting for the round to settle**: joining a round's into one, and waking a home for every one
- **Rooms' own path**: the 60-turn rollover (`chats::MAX_TURNS`), three late turns (`rooms::MAX_LATE_TURNS`), one answer
  each after a member speaks up, dropping reports and follow-ups when the user writes, and refusing `send_message` to a
  bot in a group (`work::tools::acting_as`)
- **Refusing** follow-ups and cards outside a chat
- **The watchdog's turn in a chat**

Gone with rounds: a question holding a round open until the work behind it is done, a page per floor, the drafts of a
conclusion, and a restart that loses questions.

## Decisions it replaces

In [conversations](../features/conversations.md), until each part is built the page there stays true:

| Decided there | Becomes |
|---|---|
| A conclusion wakes its home, like a report ([conclusions](../features/conversations.md#conclusions)) | The fork decides; without `now` it waits quietly |
| What a side submitted goes home as one conclusion, once its round is over | Each goes home at once |
| A question asked from a chat or a thread is answered there ([questions](../features/conversations.md#questions)) | The asker's fork reads it, on the page they share |
| Ordinary rooms stay apart: @-mentions, 60-turn sessions, no conclusions | The same path as every page |
| `MAX_LATE_TURNS`, `MAX_TURNS` stay ([round limits](../features/conversations.md#round-limits)) | Gone. The ten-minute wait stays |

Rounds replaced these there: outstanding work kept an exchange open, a new exchange read only the lines after a
boundary, a pair had one row for each floor, and the asker's home read the answer to what its fork had asked.

It also replaces how a group picks who answers and how members reach each other in [groups and
replies](../features/groups-and-replies.md), how a thread is told and asked in [talking to a
thread](../features/work.md#talking-to-a-thread), and `replace` in [steering](../features/work.md#steering).

## Pull requests

| # | Builds | Done when |
|---|---|---|
| 1 | **Built.** [**Rounds**](#1-rounds) on every page of two sides: one open round, questions with their state, longer work, the round's level, its opening, Stop and restart, the upgrade, the real-agent test tool | The circle above resolves, every restart point and the upgrade are tested, the old boundary code is gone |
| 2 | [**Records**](#2-records): conclusions at once, the original words, the home's list, reading a page by its address. The capsule, the divider and the page's conclusion on every client | No bot's answer enters a chat directly, and no client draws a round twice |
| 3 | [**Threads and their work**](#3-threads-and-their-work): talk always with a thread's fork, `update_task`, `steer_task` without words; siblings, outside parties and the cloud connector. Titles that follow the work, and the brief with later words on every client | A thread's own session holds only what the user typed there, its work and what its forks brought home; no client shows an old title |
| 4 | [**What comes back**](#4-what-comes-back): reports, a thread's questions, late answers, follow-ups, cards and the watchdog on one way in | `ask_chat`, `thread_reply` and `peer` are gone, and a bot limited to one thread never waits for itself |
| 5 | [**Several recipients and groups**](#5-several-recipients-and-groups): lists in `to`, `group:<id>`, who answers the user, no @ between bots. Every client | The code only rooms used is gone; the user's own limits still hold |
| 6 | [**Release**](#6-release): prompts tuned with real agents, the website and its demo, dashboards, the version and store notes | The real-agent criteria hold |

They build on each other and merge in this order. Each carries its own tests, docs, manual pages and events, raises
`SCHEMA` for what it stores, and leaves `dev` working. Host paths below are in `host/src/chat/`, or in `host/src/` when
they start with `agent/`, `routines/`, `store/` or `tui/`.

### 1. Rounds

**Built.** How it works is in [conversations](../features/conversations.md#rounds): `rounds/` opens, joins, settles,
stops and restarts a round and says whose turn it is, and `store/rounds.rs` holds the two tables. The old boundary code
is gone. Every page of two sides moved at once, a thread's, an outside party's and another computer's too. Groups keep
`group/rooms.rs` and `group/speak.rs` until 5. `ask_chat`, `thread_reply` and `peer` ask the new module until 3 and 4.
**Clients:** none. The host works out `data.request.status` and the `conversation` row from the new tables until 2
replaces them.

**Decided while building it**, by the five rules, with the simplest answer that is the same everywhere:

| Question | Answer | Why |
|---|---|---|
| Do the user's rules make a round stricter? | No. A round's level is only what was said, reported or read in it. The rules are read again at every turn | A rule the user changes applies from the next turn, in the same round too |
| A running turn, when a stricter message comes? | Goes on as it was held. The next turn is held further | It hasn't read that message |
| Stricter words from an earlier round? | Only said to be there, and so is a record's topic when any of its conclusions is. What the user quotes is read whole and holds the turn | Else a freer turn would read them, or an old message would hold a new round |
| Who hears "under way"? | Forks. A chat, a thread, an outside party or another computer that asked hears the final answer | A fork could end its own part meanwhile. The others would be woken, or sent a letter, for nothing |
| Does a thread's question to its bot wait for the work it led to? | No, the bot's word is the answer | [Nothing waits for itself](#4-how-results-come-back) |
| A report its fork has nothing to add to? | Answers the question with its own words. Several reports for one question share one turn | The outcome always arrives |
| Words to whoever asked, while something started for it still runs? | Count as "so far". Naming the question in `replyTo` answers it at once | A fork can report on the way without ending its question |
| What an agent leaves running in the background? | Is part of its turn: the question waits and the round stays open, while the page goes on. If the agent says nothing once it ended, it is asked once | Only that session can tell what came of it |
| What somebody else asked for? | Goes to them alone. A report or an answer goes home by itself only when nobody waits for it | One matter reaches a home one way |
| A fork that hands something on more than once in a round? | Its home hears all of it as one conclusion, in order, at the strictest of those turns' levels. The same words again add nothing | Nothing it handed on is lost, and its home is woken once |
| An answer below Allow to what a chat itself asked? | Its fork there reads it, and the chat hears what the fork hands on, else the answer as it came, framed at its level. That also holds when the fork's turn failed or never ran | A chat is never held, and the outcome always arrives |
| What names a conclusion on finished work? | The newest of the reports its fork read, which also says whether that work failed. A task that stayed done because it couldn't be taken up again hasn't | It says what the task says |
| An answer to something asked from a page the user stopped? | Stays where it was given | The user ended the talk that wanted it |
| A turn that was cut off, when the rules changed? | Goes on under the rules as they are then | Rules are read at every turn |
| A letter for a computer that is away? | Holds no round, is sent again by the next host, and ends after a day. An answer to another computer counts as heard once that computer has it | It has no turn to take here |
| What if asking fails halfway? | Nothing is left: the message, its capsules, the question and the round are one write | A question without its message, or the other way round, would never end |

**Until the later parts are built:**

- A conclusion goes home once its round is over: all a fork submitted there as one, also when its turn failed or the
  user stopped the round. Work holds no round, so a talk about a task and that task's report are two rounds, and a home
  can hear of each: the forks' guidance keeps that to what the home needs. 2 makes them records it reads with its next
  turn.
- What a finished thread's fork hands on stays in the record, since a conclusion doesn't take up ended work again.
- The clients show `passed` as completed, and a question that was stopped or whose task ended as cancelled, until 2
  brings the one set of states.
- A fork still can't show a card, and the watchdog still writes to the chat, until 4.
- A changed name, description or About reaches a fork with its next round. The one added line comes with 5, where a page
  can change its members.

**Tested** with stand-in agents: the circle of three, a question that joins an open round, a stricter message midway, an
answer that comes after work, Stop, and a host killed at every step of a round (`rounds/tests.rs`,
`host/tests/rounds_e2e.rs`). The upgrade has its own tests, and one that runs on a copy of a real database and compares
the level of every message (`CODYNC_UPGRADE_DB`, in `store/schema/into_rounds.rs`).

**The real-agent tool** is [`tools/conversation-eval/`](../../tools/conversation-eval/README.md), on a disposable host.
Its scenes are the ones the tools of now can play. Each later part adds its own.

### 2. Records

- **New.** What a fork submits goes home at once and waits for the home's next turn, or wakes it with `now`. The opener
  gets the original words when its fork submitted nothing. `search_history` takes `where` (`memory/tools.rs`). A home's
  turn opens with one list of tasks and talks (`lines` in `work/tasks.rs`), which `work_status` returns too.
- **Goes.** What a round keeps until it is over (`SideState::said` and `owed` in `store/rounds.rs`), the cards kept
  beside a message in `team/conclusion/timeline.rs`, and `home`, `to_thread`, `take`, `read` and `restore` in
  `team/conclusion.rs`.
- **Wire.** `data.round`, `conversation.rounds` and the one set of states.
- **Clients.** The capsule as [decided](#how-it-looks), the page's divider, and the conclusion where it was submitted:

| Client | Files |
|---|---|
| Desktop | `ConversationCapsule.tsx`, `conversation-state.ts`, `ChatRows.tsx`, `ThreadChat.tsx`, `chat.css`, `shared/models.ts` |
| iPhone | `ConversationCapsuleRow.swift`, `ChatRows.swift`, `ChatView.swift`, `ThreadChatView.swift`, `ConversationLink.swift`, `EntryData.swift` |
| Android | `ConversationCapsuleRow.kt`, `ChatRows.kt`, `ChatScreen.kt`, `ThreadChat.kt`, `BotConversation.kt` |
| Terminal | `tui/app/chat_items.rs`, `tui/app/model.rs`, `tui/view/transcript.rs` |

- **Proof.** Each conclusion is read exactly once, by the next turn of any kind or at once with `now`, also when the
  host dies in between. One round is one capsule in whatever order its events arrive. Playwright `conversation.spec.ts`
  and Maestro `bot-conversation`, in light and dark.

### 3. Threads and their work

- **New.** `update_task` out of `work/tell.rs`, and `thread_update` out of `to_own` in `team/control/threads/send.rs`,
  with `schema.rs`, `access.rs` and `cloud/src/routes/assistant-tools.ts`. It keeps `clientRequestId` and the level
  checks. `set_name` works in a thread (`profile.rs`, `work/rename.rs`).
- **Stored.** `notes` and `relayed` become one list with who and when. `titleBy` and `stoppedBy` are new. Ended work
  with new words waits in line like new work, where a full bot refuses it today (`room_to_reopen`).
- **Changes.** `send_message` to a thread always reaches its fork (`send.rs`, and `tell` in `work/tools.rs`). Words
  between threads do already. Its bot's words to work that runs or waits don't yet, nor an outside party's to a thread
  it started. `steer_task` keeps `first`, `start` and `stop`. `thread_steer`'s `retry` is refused for what the user
  stopped. The chat's guidance (`BRIEF` and `EACH_TURN` in `work/prompts.rs`) says [how a change goes](#1-who-talks).
- **Goes.** `now` and `intent` on `send_message`, `replace` in `work/steer.rs`, refusing words while the user writes in
  the thread, and the copies of a brief and its later words on the page (`assigned` and `mirror` in
  `work/exchange.rs`): the task shows them now.
- **Clients.** The task's details show the brief and the later words, with who and when; a waiting task has them too.
  Every place reads the one title. Today's line about whose words a thread got (`shared/threads.ts`, `ThreadTold.swift`,
  `ThreadTold.kt`, `tui/view/thread.rs`) becomes that list. New tool names in `agent/bot/tool_label.rs`.
- **Proof.** `update_task` in every state of a task, from the chat, a fork and an outside party, and refused for a fork
  held to a level. A name the user gave is never written over. `work_e2e.rs`, the cloud tests, Playwright
  `thread-sources.spec.ts` and Maestro `thread-asker`.

### 4. What comes back

- **New.** One way in for everything the [table](#4-how-results-come-back) lists: it joins the open round or opens one.
  A thread that only waits for an answer gives its place up and is first in line after it (`capacity` in
  `work/dispatch.rs`, `work/phase.rs`). The watchdog reads every running turn, a fork's too, and writes a line on the
  page (`work/watch.rs`).
- **Goes.** `work/ask_chat.rs`, `work/thread_reply.rs`, `work/peer.rs` and the rest of `work/exchange.rs`; the address
  `coordinator`; `report_home` in `team/conclusion.rs`; `Cmd::Watchdog`; the refusals outside a chat in
  `routines/follow_up.rs`.
  `work/overlap.rs`, `work/level.rs` and `work/sweep.rs` use `peer` and `ask_chat` today and move along.
- **Clients.** A card opened on a page also shows in the bot's chat. A thread that waits for an answer says so in the
  list.
- **Proof.** With one place, a thread asks its bot for something that needs other work, and both finish. A question
  whose answer is an update of the task that asked ends once. No report, answer, card or follow-up is lost at any
  restart point (`work_e2e.rs`, `watchdog_e2e.rs`, `decision_e2e.rs`, `routines_e2e.rs`).

### 5. Several recipients and groups

- **New.** `to` takes a list and `group:<id>`. The first member answers the user, and the next one when it passes or
  fails.
- **Goes.** In `group.rs` `speakers`, `responders`, `cited`, `named_by` and the clip `LINE_CHARS`; `MAX_LATE_TURNS` and
  the rest of `group/rooms.rs`; `MAX_TURNS` in `group/chats.rs`; `group/speak.rs`; the refusal in `acting_as`
  (`work/tools.rs`). `HISTORY_LINES` and `MEMBER_TIMEOUT` stay, and so do the user's own limits on a group.
- **Clients.** Recipients beside the sender's name, up to three names in one capsule, the steps in one line, and the
  quiet line when nobody has anything to add. `@` stays for what the user types.
- **Manual.** `web/content/docs/groups.mdx` (who answers) and `teamwork.mdx`.
- **Proof.** A group and a page of three behave the same in one set of tests. Playwright and Maestro `group-task` and
  `group-artifact`, and a new flow in which the user names nobody and the first member passes.

### 6. Release

- The [real-agent checks](#real-agent-tests), 20 runs each on Claude Code and Codex, and the prompts tuned until they
  hold.
- `npm run build:demo` once, since the website's demo is built from the desktop app, and the parts of the site that
  picture a chat.
- `minApp` and `minHost`, 2.66.0, `WhatsNew.md` of both phone apps, the PostHog dashboards.
- Every page this plan names is read once more against the code. The plan itself shrinks to what is still open.

## Analytics

Built with rounds: `round_opened`, `round_settled` (in place of `conversation_settled`) and `question_ended` (its state
and reason, whether it went through "under way"). New: `record_delivered` (`quiet`, `now`, `original`, `failed`),
`stray_mention` (a bot wrote @member and didn't message it), `group_answered` (how the first member was picked, how many
passed, how many answered).
`work_updated` replaces `work_told`: the task's state, whether a title came along, called by a chat or a fork, whether
it follows a talk with that thread, and whether that talk already gave the thread a conclusion. `message_routed` gains
the number of recipients, `conclusion_submitted` gains `now`, `thread_renamed` gains who did it. `conclusion_lost`
counts only real losses. `chat_asked`, `chat_answered` and `group_message_bot_refused` go. `main_chat_held` stays at
zero.

## Real-agent tests

Stand-in agents test delivery, restarts, levels and the circles above. Whether a model follows the guidance needs a real
one: the agents already installed on the maintainer's computer, in a sandbox, 20 runs each on Claude Code and Codex.

| Checked | Passes at |
|---|---|
| Writes @ without messaging | At most 1 of 40, and no work stalls |
| Messages a member by the address it was given | At least 38 of 40 without `list_bots`, never the wrong one |
| Five tasks: only the last wakes the chat | At least 18 of 20 exactly once; the records are there in the rest |
| Wrong direction found halfway | The conclusion has `now` in at least 18 of 20 |
| A change to a working task that takes more than a sentence | Talked through with the thread's fork first in at least 18 of 20. The thread reads it once, as one update, and never before the chat decided, in at least 19 of 20. The update says what changes, what stays and what to finish first in at least 18 of 20 |
| A change that one sentence makes clear, or that can't wait | `update_task` without a talk first in at least 18 of 20, and the thread follows it in all of those |
| A plain question to a working thread | `send_message` in at least 18 of 20 |
| A change that was only talked about | It still reaches the task as an update in at least 18 of 20 |
| What the work is changes | `update_task` brings a title, or the thread renames itself when the user typed it there, in at least 18 of 20; a small correction leaves the title in at least 18 of 20 |
| "Under way", then the answer | The real answer reaches whoever asked in at least 19 of 20 |
| A report goes home | The chat gets a conclusion, never the whole report, and it says where the original is in at least 18 of 20 |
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

**Computed, not measured**, with each turn at the 96k above (a thread's session is about as large, 237k at the end of
the median one):

| Case | Today | After |
|---|---|---|
| One plain task | 2 turns, 190k | 2 turns, or 1 when nothing has to be said |
| A task with two questions and a one-sentence correction | 4 turns, 380k | 6 turns, 580k: a question's answer is read by the thread's fork first; `update_task` costs no turn of its own |
| The same, with the correction talked through first | 4 turns, 380k | 9 turns, 860k: a talk of one exchange costs what one question to a bot does. 8 turns, 770k, when the chat's fork sends the update itself |
| One question to a bot | 2 turns, 190k | 3 turns, 290k |
| Three members, nobody named | 3 turns | 1 when one answers, 3 with one more and a wrap-up |

**Codex forks pay for their chat once.** Of 32 in the same logs (November and December 2026), with a first call of 52k to
199k tokens, 4 read at least 90% of it from the cache, 5 read 6% to 22%, and 23 read nothing, also when the chat had
rested for seconds only. Later calls of the same fork are cached.

**Missing until measured**, in a sandbox before the first pull request merges: a chat quiet for 70 minutes, condensed and
not; forks of a thread; and whether the chat's own turn reads back what a cold fork wrote. `usage.py` in
`tools/conversation-eval/` reads all of it from a host's logs. If questions cost too much, the prompt changes (more in
the brief, fewer questions), not the path.

## Risks

| Risk | Seen by | Answer |
|---|---|---|
| All work done and nobody tells the user | Share of `original`, wake rate | The capsule and its dot; then the prompt |
| Changes still drop into a working thread with no talk first, or in pieces | Updates of a working task that follow no talk; the real-agent check | The chat's guidance |
| A change is only talked about and never reaches the task | The real-agent check | The thread's fork says it has to come as the task; then the prompt |
| A thread hears a change twice, or before it was decided | The real-agent check; updates after a talk that already gave the thread a conclusion | The forks' guidance |
| A home gets "under way" and never the answer | Questions `waiting` with nothing running for them: zero (`question_ended` with the reason `lost`) | Built: worked out again at host start and on the watchdog's beat (`rounds::sweep`) |
| A long round's forks know their home only as it was | Age of a round's forks | Rounds end sooner now: work, cards and offline computers hold none |
| More usage | Turns per user message against the numbers above | The prompt |
| Processes and session files per round | Measured before the first pull request merges | Built: a round's agents stop when it settles, and their sessions go where the agent can delete one (Codex can, Claude Code can't) |
| The upgrade loosens a level | Built: a test compares every message | Unknown counts as Ask |

Not known yet: whether every agent can fork a session in the middle of a turn. One that can't starts a new session with
the newest messages and the opening words.
