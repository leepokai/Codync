---
description: Read before you change how a bot's work shows in an app, such as the capsule over the message box, Threads, Event box and Recent on its Details, cutting in, a roster row's line, a thread's page, or its keys in the terminal.
---
# A bot's work in the apps

The four clients show the same rows, words and actions, read from `bot.work`, `bot.maxThreads` and `bot.groupChats`
([wire](../work.md#wire)). The rules are written once per client: `apps/desktop/src/shared/work.ts`,
`CodyncKit/Models/WorkTask.swift` and `WorkThread.swift` on iPhone, `core/Work.kt` and `WorkWords.kt` on Android,
`host/src/tui/manage/work.rs` in the terminal. A host that sends no `work` shows none of it, and a task whose status a
client doesn't know is left out.

## Contents

- [The capsule](#the-capsule)
- [On the bot's Details](#on-the-bots-details)
- [Every bot's work](#every-bots-work)
- [A thread's page](#a-threads-page)
- [Where a thread works](#where-a-thread-works)

## The capsule

Over the message box of the bot's own chat, never a group's, while any task works, needs the user or waits
(`capsuleLabel`):

| The box | What it reads |
|---|---|
| A task needs the user | `Work · Needs you`, then the counts |
| One task works, none waits | `Work ·` what its thread does (its [phase](../work.md#phases-and-whose-move-it-is) between turns, else its activity, else the title), and since when that began (`activeSince`; no time without it) |
| Anything else | `Work · 2 working · 3 waiting`, a part left out at zero |

Its text opens the bot's Details. With exactly one task that a thread has, it holds **Stop**, which asks *Stop this
task?* first.

What a thread puts in the chat (a card, a file, a voice note, an artifact) carries one quiet line, `Work · <title>`,
from `data.thread` and `data.task`.

## On the bot's Details

Top to bottom, without the sections that have no row:

- **Threads**, headed by the seats in use of the most allowed (`2 / 3`; `2 / ∞` when Unlimited). First the tasks that take
  a seat, needs-you before working, then a faint **Free** row per seat not in use. What works
  [outside the limit](../work.md#in-the-apps) follows a small gap below. An idle bot has no Free rows.
- **Event box**, headed by how many wait: the waiting tasks numbered in the order they will be taken, each with why it
  waits.
- **Later** (the bot's [follow-ups](../follow-ups.md#in-details)), its **Routines** and, but in the terminal, its **Dev
  servers**.
- **Recent**: tasks that ended in the last day, done with the time taken, failed and stopped with why. The terminal lists
  the bot's [older threads](../work.md#older-threads) after them.

**What a row holds.** The mark of how it stands, the title with one line on how it goes, and on iPhone, Android and the
desktop [where its thread works](#where-a-thread-works). Before the title of a routine's run is the routine symbol (`↻`
in the terminal). A task from a host that still made another bot's request a task has that bot's face there, or no
mark for a bot this app doesn't have.

**Why a task waits** (`waitText`): **Next up**, **3 ahead**, **Follows what it works on**, **Waiting: Claude Code usage
near limit**, **Waiting: resends at** a time, or **Was cut in on; starts again**; **Waiting** when the host gives no
reason a client knows. A row held near the usage limit reads its reason whole.

**What a row does**:

| Action | On | Terminal key |
|---|---|---|
| Open its thread; without one yet, what the task was given | Any row with something to open | `↵` |
| **Stop**, which asks | A task a thread has | `X` |
| **First** | A waiting task but the first | `F` |
| **Cut in** | The first waiting task, when it can (below) | `C` |
| **Start anyway**, and **Slow down near usage limit**, which opens that setting | A task held near the usage limit | `S`, `U` |
| **Drop** | A waiting or ended task, a plan not started yet | `D` |
| **Try again** | A stopped or failed task; not another bot's request | `A` |

A row that needs the user opens its thread too, where the card it waits on shows. Only one without a thread opens the
bot's chat at the card.

**Cutting in** is offered when every seat is taken, some working task may give way, and the first in line isn't held by
unfinished work or the usage limit (`canCutIn`). It asks: *Let "…" cut in*, *Every thread is busy. Pick the task that
gives way: its thread closes and the task starts again later.*, with a row for each task that may: the bot's own that
hold a seat, never a routine's run or a thread the user started (`givesWay`). A bot whose host sends no `maxThreads`
counts as having 3 seats.

## Every bot's work

The phones' **Threads** tab and the desktop's Threads page list every bot's threads
([threads open beside the user](../../design/ui-conventions.md#threads-open-beside-the-user)). In the terminal `E` from
the roster opens the page of every bot with a live or waiting task or a plan not started yet: a heading per bot, in the
roster's order, over its Threads rows and its numbered Event box rows, with the keys above. `↵` on a name opens that
bot's Details. With no work anywhere it says `No work`, and an open page closes once nothing is left.

**A roster row's line** is the most pressing thing (`rosterLine`, `botLine` on Android): what the chat waits for,
**Needs you** for a task's card, what the chat does, `2 working · 3 waiting`. With none of them the desktop and the
terminal show the last message; the phones do only after a failed turn, and say what a bot is until its first message
([the bot list](../../design/ui-conventions/phone-navigation.md#the-bot-list)).

**Away from the chat** a client follows `bot.outside` ([outside the chat](../work.md#outside-the-chat)), and the chat's
own status with a host that doesn't send it: the avatar's mood and needs-you badge on every client, the desktop's
island and tray, the iPhone's Live Activity and the widgets, Android's ongoing notification and widgets. So a bot whose
chat is idle shows working while its tasks work. An update that comes by push carries the status only: the line needs
the app.

**Known gaps of the phones' Threads list:**

- **It can stop early at [older threads](../work.md#older-threads).** It asks for the next page as its end comes into
  view, and again each time the number of its threads changes. A page whose threads are all listed already, as after a
  day on which many ended, changes nothing, so the list stays there until its end has left the view and come back. Tried
  on Android (`ThreadsView.kt`), read in the code on iPhone (`ThreadList.swift`). The desktop asks again after every page
  (`ListEnd`).
- **The count beside a heading of Group by status** is in the heading's `secondary` ink on iPhone. On Android, on the
  desktop and in the iPhone's own bot list it is in `tertiary`.

## A thread's page

How each client opens one and what its header holds: [conversation details](../../design/ui-conventions.md#desktop-conversation-details),
[a thread's header](../work.md#a-threads-header). What it shares with every client:

- **What it was told** first stands folded on top, or the [capsule](../work.md#whose-words-a-thread-got) of the
  conversation the task was handed out in.
- **What the thread put in the bot's chat** (`data.thread.id` is the thread's) joins its transcript in time order, the
  thread's own first at the same moment, but the card it waits on is always last (`threadEntries`).
- **⋯ on the phones** leaves out what would only lead back: in the bot's details both **Open chat** and **Details**,
  and in a thread opened over its bot's chat **Open chat** (iPhone; Android opens that thread in the bot's details, so
  it has neither).
- **The title on the phones** takes the room the buttons at the top right leave; a tap on it shows it whole
  (`TaskWordsSheet`). Where they leave hardly any:
  - **iPhone**: the system's bar draws no title at all with less than about 75 points for it (measured on iOS 27.2; iOS 26
    wasn't tried), as beside a pull request, **Try again**, the ring and **⋯** on a phone 375 points wide, or a pull
    request and a plan on one of 402. The page sees that (`ThreadBar`) and shows the title and how the thread stands on a
    line of their own under the bar, on the page's ground: there messages end at an edge and don't blur away. With more
    room they stay in the bar, cut: at 402 points a failed thread with a pull request keeps the first letters of both.
  - **Android** has no such line and cuts the title. From a text size of 1.5 times a plan thread's **Planning · read
    only** is one line, cut too where it has no room, and the header's blur reaches down to it (`HeaderEdge`), so no
    message reads through it. Known limits at twice the size: on a phone 375 dp wide that line reads **Plannin…**, and on
    one of 320 dp only the bot's avatar is left of the title beside a pull request and a plan (a tap on it opens the same
    sheet), and only dots beside a pull request and **Try again**.
- **The message box** (**Message this thread**) shows where the host says `talk`, with + for files where it says
  `talkFiles`. Each client keeps a draft per task, apart from the chat's. The phones have no dictation there; the
  desktop has.
- **A new thread's box on the phones** ([its page](../../design/ui-conventions/new-thread.md)) has one draft per
  computer, whoever the thread is with; its words go along to a bot on another computer. Once the thread has come, its
  page takes this one's place, and the next **New thread** opens empty, or with the words typed while the thread was on
  its way. Known limits when the user goes back before that (read in the code, not tried on a phone): the thread still
  starts once the computer has the message, and the next **New thread** can show the words just sent, so that Send would
  start a second thread with them.
  - **Android** empties the draft only once the thread has come, or 10 seconds after the computer took the message
    (`THREAD_START_MILLIS`). Known limit: with words typed meanwhile it isn't emptied, and the words sent stay in front
    of them. A page opened before that keeps the words: its box (`ThreadComposer`) reads the draft as it opens and as
    the thread goes to another computer, and doesn't follow it otherwise, which a chat's box does.
  - **iPhone** empties it as soon as the computer took the message, and the box follows: words typed from then on stand
    alone. Known limit: with words typed before that it isn't emptied (`clearComposerDraft` and the box take out only
    the very words sent), and the words sent stay in front of them, as on Android. A page left before the computer took
    the message stops waiting for the answer, so the words stay in the draft.
- **A message that waits** offers **Edit**, **Send now** and **Remove**: under its bubble on the desktop, which reads
  **Queued**, and in the tray over the box on the phones, as a chat's.
- **A thread that takes no message** has no box and one quiet line where its result has another owner: *Read only:
  another bot's request*, or *a routine's run* on a host before `hello.routineRunsTalk`; **Stop** is beside it while it
  runs. A thread that is gone has neither.

In the terminal the box takes the keys with `i` or `↵` and gives them back with `Esc`, so the page's letters type while
it has them; `↵` sends, `⇧↵` or `^j` starts a new line, and what waits takes the chat's `S` (now), `D` (remove) and
`E` (edit). `tab` and `⇧tab` pick what the thread shared and its capsules, and `↵` opens the picked one. `w` shows what
the task was given.

## Where a thread works

One line (`whereLine`): the branch with the branch symbol (`⎇` in the terminal) while the task has a worktree, else the
folder with the computer's home as `~`, **Own folder** for the one Codync made for it, or `computer:/path` on another
computer. The home is shortened only at a separator, `/` or `\`; a folder too long is cut in the middle, so its last
name stays. In the thread, a click or tap copies the full path (**Copy path**, then **Path copied**); in a list the row
is one button and copies nothing. The terminal has the line in the thread's heading alone, and copies nothing.

With a host whose bots have projects, Settings mark a project in a git repository with the branch symbol (not in the
terminal). With an
older one that has worktrees, a line under the folder says **Git repository**, **Not a git repository** or **Git isn't
installed on this computer** (`bot.gitRepo`, `bot.gitInstalled`), with a button to the manual's page on working folders
everywhere but in the terminal.
