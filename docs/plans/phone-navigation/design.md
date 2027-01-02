---
description: Read when you build or change a part of the phones' navigation and need its sizes, its gestures, what a tab shows, where a link lands, or how Android and the iPad differ.
---
# Phone navigation: the design

Part of [Phone navigation](../phone-navigation.md). Points on the iPhone, dp on Android. Every space, corner and color is a token of the [visual language](../../design/visual-language.md); the numbers here say which place they make.

## Contents

- [What each tab holds](#what-each-tab-holds)
- [Where things went](#where-things-went)
- [The drawer](#the-drawer)
- [Gestures](#gestures)
- [The row of tabs](#the-row-of-tabs)
- [Dots](#dots)
- [The message box](#the-message-box)
- [Threads](#threads)
- [More](#more)
- [Links and what opens them](#links-and-what-opens-them)
- [Android](#android)
- [iPad](#ipad)
- [Accessibility](#accessibility)

## What each tab holds

| Tab | First page | The drawer on it |
|---|---|---|
| Bots | The last bot's chat. Without a bot: what the empty list says today | The bot list: pinned (workflows too), each computer with its sections, Hidden |
| Threads | The last thread. A new one after ＋, a second tap on the tab, or when there is none | The thread list in today's groups |
| More | Four cards | The bot list |

Each tab stays as it was left. A tap on the tab being shown goes back to its first page; there already, Threads gives a new thread, without opening the keyboard. ＋ opens it. A new thread left empty comes back as the last thread, one with words in it comes back as it was.

The app remembers the last bot and the last thread for each account.

## Where things went

| Before | Now |
|---|---|
| Five tabs | Three |
| The lists' bar: avatar, title, filter, search, new | The same row at the top of the drawer |
| Settings tab | First row of the account's sheet, a page of it |
| Manage computers in the filter menu | Still there, and Computers in the account's sheet |
| Back at the top left of a chat or thread | The menu button, with a dot |
| Workflows, Extensions on a computer's heading | More |
| Browser tab; Network inside Manage computers | A card each |
| Back, at the start of a thread's bar | The menu button; the bar's end keeps the pull request, Try again, plan, usage and ⋯, without a ＋ |
| A new thread's choices inside the box | A row over the box; computer and worktree with the folder |

## The drawer

- `min(354, width - 44)` wide: today's bar needs 354, and the 44 left beside it close the drawer.
- It lies under the page, which moves to the right as a whole, corners 50, over a veil (text at 13%, dark 7.5%). The drawer's content follows from 34 to the left.
- While searching it takes the whole screen, and bots can be grouped by status, those that need the user first.
- What its rows say, and when they have a second line: [the bot list](../../design/ui-conventions/phone-bot-list.md).
- The rows of a computer that can't be reached are dimmed, and its heading has Reconnect.
- A tap on a row closes the drawer, shows that bot or thread and takes the pages over the tab's first page away. A pinned workflow goes to More, Workflows, that workflow.
- A question asked in a bot's chat has no thread of its own: its row opens that chat, as today.

## Gestures

- A swipe right opens the drawer on a tab's first page, and goes back on a page over it. A thread opened from a bot's chat is such a page.
- A table or a code block scrolls first, unless it is at its start or the finger began within 24 of the left edge.
- It takes over where the phone itself tells a swipe from a tap, when the way across is more than 1.15 times the way down.
- On release it goes where the throw would rest: open when `x + velocity × 0.42` is past half its width. Past its end it follows at 0.18.
- The spring has no bounce: response 0.36 for the drawer.
- A drawer that starts to move puts the keyboard away. A new touch takes over a drawer still moving.

## The row of tabs

236 wide, 40 high, 26 from the bottom of the screen, three places of 64 every 86. The chosen one has a ground (text at 12%, dark 13%, corner 22) and a heavier symbol: the bot mark at 26, `checklist` at 20, `circle.grid.2x2` at 21.

It moves with the page when the drawer opens. It gives way (70 down, fading) while the user types, while a thread opened from a chat is up, and while a conversation is read back: more than 26 up and over 90 from its end. More than 26 down, or the newest message, brings it back. The pages behind the four cards keep it.

## Dots

9 across, a ring of 2 in the page's color. They stand where a tap shows what they speak of: the menu button's on the threads in the drawer (Threads) or on the other bots (the two other tabs), the tabs' on what is behind them. What the user is looking at has none. Amber is a card that needs the user.

## The message box

At rest one row, 48 high: ＋, the words or in the middle what it is for, dictation and Call, Send or Stop. Written in it has two, 86 high, the words (up to eight lines in view, fewer where the box would reach the header) over the same row, now with the model. A new thread's box does the same, and who and where come over it. 80 from the bottom (28 when the tabs gave way), 16 at the sides, 8 over the keyboard. At rest its top stands 128 from the bottom of the screen; it was 135, without tabs under it. How it opens, folds and is held: [the box on the phones](../../guides/composer/phone-box.md).

## Threads

A thread's title is in the middle when it fits there, else between the buttons, and on an iPhone without room for it there [on a line under them](../../features/work/in-the-apps.md#a-threads-page). Over a new thread's box, once it is written in, stand who it is with (a bot, or an agent without one) and where it works (computer, folder, worktree), and in it what it runs on (model, mode), each as last time, so a thread can be sent without choosing. Sent, the page becomes that thread. How it is built: [a new thread](../../design/ui-conventions/new-thread.md).

## More

Two columns of cards, no color: symbol, name and one line on what would make somebody tap: how many runs need the user, browsers open, computers online, what is installed. With more than one computer the button at the top right chooses whose Workflows, Network and Extensions are shown; Browser lists every computer's. How it is built: [the More tab](../../design/ui-conventions/phone-more.md). A box at the bottom, where the message box stands on the other tabs, searches the computer's workflows and what it can add (connectors, skills, agents); it comes with the row of three icons, which gives it that place.

## Links and what opens them

| What is opened | Where it lands |
|---|---|
| A bot: notification, widget, Live Activity, Shortcut, share, `codync://bot/…` | Bots, that chat |
| A thread's notification | Threads, that thread |
| A workflow's notification, `codync://workflows[/id]` | More, Workflows, that workflow |
| `codync://plugins` | More, Extensions |
| `codync://usage` | Usage, over the tab in front |
| `codync://computers` | Computers, over the tab in front |

Each puts the drawer and the pages in the way aside. Android restores the tab after the system closed the app, but not one saved by another version of the app: its tabs and pages may no longer exist.

## Android

- Both edges belong to the system's back gesture, so the drawer opens from a swipe in the middle or from the menu button.
- Back closes a menu, then the drawer, then the page on top, then leaves the app.
- The drawer's header is Android's own: three round buttons of 44, the title at 17 in the middle, Cancel while searching. At 360 wide the gaps go from 8 to 4 and the line under the title goes.
- The row of tabs stands above the gesture bar or the three buttons.

## iPad

The tabs stay in the system's bar along the top, with their names. Wide enough for both: the list stands beside the page, always open, and there is no menu button. An Android tablet has its list there too, and keeps the row of tabs at the bottom.

## Accessibility

- The row is a tab bar to VoiceOver and TalkBack: each tab says its name, whether it is chosen and what its dot means.
- The menu button opens the drawer without a swipe. An open drawer is the only thing they read, and the escape gesture closes it.
- At the largest text sizes the drawer's rows wrap and the icons keep their size.
- With less motion asked for, the drawer and the row change places without the travel; a drag still follows the finger.
