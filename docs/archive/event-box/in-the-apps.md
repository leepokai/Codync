---
description: Read when you ask why a bot's Details, capsule, event box rows and cut in look as they do in the four apps.
---
# The event box: in the apps

Part of [the event box](../event-box.md). As planned and built in November 2026; what runs now is in [a bot's work in the apps](../../features/work/in-the-apps.md).

## Contents

- [In the apps](#in-the-apps)
- [As built (clients, stages 3 to 8)](#as-built-clients-stages-3-to-8)

## In the apps

**Decided.** The chat stays as it is: messages and what needs the user. The capsule is the one sign of work. The bot's
inspector changes so that **Details is what the bot does** and **Settings is how it is set up**.

**Capsule** (above the composer of the bot's own chat, while any task is live or waiting):
`Work · 2 working · 3 waiting`; `Work · Needs you` first when any task needs the user,
with the counts after it. One working task and nothing waiting: `Work · <its activity or title>` and
the time, as today. It opens Details. Its Stop (one task working) asks once, then `stopWork`.

**Details** (the inspector's first tab; the phones' bot details), top to bottom, empty sections left out:

| Section | Rows |
| --- | --- |
| **Threads** | The threads that run now. The heading carries `2 / 3`: how many run, of the most allowed. Tasks that need you first (the attention mark, what the card asks; opens its thread, which shows the card), then working tasks (the thinking orb, the thread's activity, elapsed time). Both kinds of row have Stop. A working row opens its thread (stage 11; the thread's transcript before it) and says where it works. A thread the bot may still start is one faint row, `Free`, so the ceiling is visible. |
| **Outside the limit** | *(Built later; since 2.58.1 part of Threads: a second, dashed card a small gap below the seats, no title, each row with an info button.)* Formerly a dashed card: the live threads that take no seat (`seat: false`: started by the user or an outside app), as the Threads rows, then the bot's chats in groups at work (`bot.groupChats`), each opening its group. The heading carries how many. Left out when empty ([work](../../features/work.md#in-the-apps)). |
| **Event box** | What waits for a thread, numbered 1, 2, 3 in the order it will be taken, with why it waits. The heading carries how many. **First** on every row but the first; **Cut in** on the first row when every thread of the bot is busy (not on a row that follows unfinished work or waits for usage), which asks which working task gives way; **Drop**. Left out when nothing waits. |
| **Later** | Follow-ups the bot set (the dashed card, as today). |
| **Routines** | As today, with **+**. |
| **Dev servers** | As today, when the bot has some. |
| **Recent** | Tasks ended in the last day: done (a ring, time taken; opens its thread), stopped and failed (the danger mark, why; **Try again**). |

**Settings** (the inspector's Settings tab; the phones' bot settings) gains what Details held: **Instructions** and
**Agent** (the agent, model, fast mode, fallbacks) go first, then Profile, Workspace, Limits (**Threads at once** first: Unlimited /
Specific number, 1 to 99, where `hello.unlimitedThreads`), Activity, Connectors, Skills.

**Cut in** asks with the client's dialog: `Let "<title>" cut in`, `Every thread is busy. Pick the task that gives
way: its thread closes and the task starts again later.`, one row per working task (title, what it does, how long), `Cancel`.

**Roster row**, the most pressing thing first: needs you; the chat's own activity; `2 working · 3 waiting` (either
part alone when the other is zero); else the last message.

**The same on every client**: a task whose status the client doesn't know is left out; a waiting task with no
reason reads `Waiting`; a host that sends no `maxThreads` gets no stepper, and the client counts 3 for whether every
thread is busy; the Threads section shows only while the bot has a live or waiting task (an idle bot's Details has
no `Free` rows), and its heading says what is true (`2 / 1` right after the ceiling was lowered); a `null` `maxThreads`
is Unlimited: the heading reads `2 / ∞`, with no `Free` rows and no Cut in ([work](../../features/work.md)).

**Terminal**: the line over the composer says the same as the capsule; `B` opens the bot's Details page, which lists
the same sections; on a row `↵` opens the transcript (the terminal's thread view), `X` stops (asks), `F` moves first, `C` cuts in (asks which),
`D` drops, `A` tries again. Agent and Instructions are on its Settings page. `E` from the roster opens the page of
every bot's work (stage 4).

**Words** (English key = Traditional Chinese): `Threads` Threads, `Event box` Event Box, `Free` 空位,
`Later` 之後, `Recent` 最近,
`{count} working` {count} 進行中, `{count} waiting` {count} 等待中, `Next up` 下一個, `{count} ahead` 前面還有
{count} 件, `Follows what it works on` 接在進行中的事後面, `Waiting: {agent} usage near limit` 等待中：{agent} 用量接近上限
(stage 11; `Waiting for usage` 等用量恢復 before it), `Was cut in on; starts
again` 被插隊，會重新開始, `First` 先做, `Cut in` 插隊, `Drop` 丟掉, `Try again` 再試, `Threads at once` 同時幾個
thread, `Let "{title}" cut in` 讓「{title}」插隊, `Every thread is busy. Pick the task that gives way: its thread
closes and the task starts again later.` 所有 thread 都在忙。選一個讓位的 task：它的 thread 會關掉，task 之後重新開始。 The strings of 2.48.0 that still
apply are reused; `{count} tasks running` goes.

## As built (clients, stages 3 to 8)

The same on iPhone, Android, desktop and terminal unless said; where it settles or differs from
[what each stage builds](stages.md#stages-3-to-10-what-each-builds):

- **3.** Before a row's title: the routine symbol (`clock.arrow.circlepath`; terminal `↻`) for a routine's run, the
  asking bot's small avatar (terminal: its name and `›`) for a request. A request from a bot the client doesn't
  have (another computer, the cloud assistant, a deleted bot) has no mark. **Try again** isn't offered on a
  request's row. **Cut in** shows only when some live task can give way (the bot's own), and the list it asks with
  holds only those.
- **4.** On the phones the **Threads** tab (its badge the highest [notification dot](../../design/notification-dots.md) of the threads the user started; it replaced the
  roster header's Work button and sheet), on the desktop the Threads page, lists the bots in the roster's
  on-screen order, each a heading (avatar, name, with the computer's name
  when there are several computers) that opens that bot's Details, over its Threads rows then its numbered Event
  box rows, with the rows' own actions. No `Free` rows, Later, Routines or Recent there. A row that needs you opens
  its thread, where its card waits (one without a thread: the chat at its card; terminal: the chat with that card
  picked); the sheet closes when nothing is live or waiting.
  Terminal: `E` from the roster (listed in the keys sheet only while there is work, an open plan counting, shown
  as `Planning`; with none it says `No work`), `↵` on a name opens Details, the task keys are the Details page's, `esc`, `q` or `E` closes.
  Screen `all_work`.
- **5.** The `Work · <title>` line is on a thread's choice card, file message, voice note and artifact
  card as on its permission card. A thread's choice card has no **Something else** row: in the chat only a press answers it.
- **7.** **Worktree per thread** is a switch in Settings > Workspace, shown only when the host says the bot's folder
  is in a git repository and sends the setting, with the caption `Threads that work at once in this repository each
  get their own branch.` The task's branch is in its thread's transcript header (terminal: `⎇ <branch>` after the
  status; the desktop shows the folder on hover), not on its Details row. Stage 11 put it on the row too
  ([as built](talking-to-a-thread.md#as-built-iphone-android-and-desktop-stage-11)).
- **8.** Each client reads `bot.outside` (the chat's own `status` for a host that doesn't send it). On every
  client a bot's avatar follows it, its mood and its needs-you badge alike (terminal: the roster row's mark), so a
  bot whose chat is idle shows working while its tasks work and needing you while one waits on a card.
  Desktop: the island's face, badge and dot and the tray's face, dot and working mark follow it; they show no
  counts line. iPhone: the Live Activity (the updates the app makes while it runs) and the widgets follow it, and
  the activity and a widget's bot row show the roster's line (`Needs you`, the chat's activity,
  `2 working · 3 waiting`). Android: the ongoing notification and the widgets follow it and show the same line.
  A widget says `Failed` only when that status is `failed`: a chat that failed while tasks still work reads as
  working on both phones. An update that
  arrives by push carries the status only, on both phones.
