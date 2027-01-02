---
description: Read before you change how the iPhone and Android apps are moved around in (their tabs, the drawer with the lists, the cards of the third), or ask why a phone screen moved.
status: building
updated: 2027-01-02
---

# Phone navigation: three tabs, a drawer and a card page

## Goal

Opening the app shows the conversation the user left, not a list to pick it from. The two lists are one swipe away in a drawer, and the bar under the thumb holds three places instead of five. Done when both phone apps open on the last bot, a swipe right on any tab's first page opens its list, every link, notification, widget and shortcut lands where it did before, and nothing of the five tabs is left in the code, the manual or the site's pictures.

Sizes, gestures and every state: [the design](phone-navigation/design.md).

## Decided

- 2026-12-31: Three tabs, Bots, Threads and More, drawn as icons alone with their names for VoiceOver and TalkBack. Why: the row under the message box must stay low, and three marks are told apart without words.
- 2026-12-31: The bot list and the thread list move into one drawer at the left, under the header they have today. Why: a list is a way to a conversation, and the conversation is what people open the app for.
- 2026-12-31: Bots opens the last bot's chat and Threads the last thread, each a tab's first page with the tabs under it. ＋, or a second tap on Threads, gives a new thread, and so does a phone without any. Why: both tabs then work by one rule.
- 2026-12-31: A call is the account's, no longer its chat's: another tab, chat or thread leaves it alone, and its bar is at the top of every page. Why: with three tabs that open on conversations people turn from page to page more than before, and on the iPhone a call ended as its chat left the screen.
- 2026-12-31: The top right of a thread's page stays as it was: its pull request's state, then one capsule with its plan, Try again, the usage ring and ⋯. No ＋ there: a new thread comes from ＋ over the list, or a second tap on Threads. Why: how a thread stands has to be seen without opening anything, so a state that can be shown stays on the page and doesn't go into a menu. This takes back #1915, which had put the pull request and the plan over the message box and the usage into ⋯.
- 2026-12-31: The third tab is a page of four cards in two columns: Workflows, Browser, Network, Extensions. Why: four things used now and then don't each need a tab, and Network was three taps deep.
- 2026-12-31: The page that adds agents, connectors and skills is called Marketplace on every client, no longer Extensions. Why: the phones' third tab has that name, and one word for two places can't be explained. Replaced the same day by the next.
- 2026-12-31: The page that adds agents, connectors and skills is called Extensions, with four squares, on every client. The name Marketplace and its puzzle piece (#1887) are taken back before any release had them. Why: people know the page by its own name and icon. Code and analytics keep `marketplace` for the page and `extensions` for where an event came from, as before.
- 2026-12-31: That tab is called More and has four circles. Why: Extensions, with its four squares, is one of its cards, and two things can't share a name and a mark. The code's own names for its page followed in the last part (`MoreTab`, `MorePage`), so that the parts between kept to one name.
- 2026-12-31: Settings and Computers are the first two rows of the account's sheet, which the avatar opens. Why: a phone's settings are opened once a month, and the avatar is where people look for them.
- 2026-12-31: What moves keeps its name and icon: Computers opens Computer management, with its gear, as before. Why: people find a page by them, so a new name or icon is a change of its own, asked for on its own.
- 2026-12-31: A bot's row in the drawer has its name, and a second line only while there is something to know of it. No time, last message or "Online". Why: the row is there to find a bot, and the chat behind it says the rest.
- 2026-12-31: What the design doesn't mention stays as the phones have it, and the new pages make room for it. Why: a change that is in no design is asked for on its own.
- 2026-12-31: What the bot list told as the app opened, the chat tells now: a new version of the app and the computers to update stand under its header, the code a computer waits with stays at the bottom of the page, and a computer taken off the phone still leaves a page that says so. Why: the list is no longer the first page, and none of these may wait for the drawer.
- 2027-01-01: Nothing else the bot list says goes: the pin, the symbol of a computer's route, *Connecting…*, what a bot is before its first message, the last words of a turn that failed, the moving mark of one that needs the user, and a pinned workflow's project, id, last run and arrow. Why: people find a row and see how it stands by them.
- 2026-12-31: The two phone apps change together in every part. Why: they are one design.
- 2026-12-31: The system `TabView` stays under the iPhone's own row of icons. Why: it keeps each tab's place and tells a chat when it is no longer on the screen, which is how messages are marked read; no public API takes the glass capsule off its own bar (tried on iOS 27.2).
- 2027-01-02: The iPhone's row stays our own and draws its lens with a shader, not with the system's `glassEffect`. Why: it is the closest to the look wanted and keeps the icons sharp. The system's glass is the alternative, with what would bring it back: [why it is drawn by us](../design/ui-conventions/phone-tab-lens.md#why-it-is-drawn-by-us).
- 2026-12-31: The drawer and its gesture are ours on both phones. Why: iOS has no drawer, and Android's is a Material part, which this app doesn't use.
- 2026-12-31: The drawer's header is laid out by us from system glass buttons. Why: a system toolbar 331 to 354 points wide drops the title, or folds Search and New into a menu.
- 2026-12-31: A swipe is judged by where it would come to rest, never by a limit on its speed. Why: a limit missed gentle flicks in the prototype.
- 2027-01-02: The message box is one row at rest and has its two rows only while it is written in; a new thread's model is in that second row as in a chat, and its two other choices, who and where, come over the box and stay while words wait. Why: most of the time a page is read, and a calmer page is worth more than the model button always in view: the model is one tap away, and a fallback's ↪ stays on the row. The price: the model, the effort, a mode that waits and the arrow for the dictation engine show only once the box is open. This takes back the decision of 2027-01-01 to keep two rows for the model button.
- 2026-12-31: In a wide window the list beside the page is the drawer's own, not the system's split view. Why: list and page stay as they are when the window is made narrow or wide, and both phones follow one rule.
- 2026-12-31: The parts go tab bar first, drawer after. Why: each step leaves a whole app, and the drawer then has one bar to move instead of the system's.
- 2027-01-01: The desktop's ＋ over its thread list opens a new thread as the last one started there was too, and each device keeps its own. Why: one button works by one rule on every client, and the choice names a computer, so no one host could keep it for all of them.

## Parts

| Part | State | Pull request |
|---|---|---|
| The page that adds agents, connectors and skills keeps its name, Extensions, and its four squares, on every client and in the manual | built | #1930 |
| The open browsers are a card for each computer, and each browser has a page of its own | built | #1889 |
| A page of cards takes the place of the Workflows and Browser tabs, with one choice of computer for them; links and pinned workflows land on them | built | #1914 |
| Three icons in a row of our own, the third called More, with four circles; Settings and Computers move into the account's sheet | built | #1969 |
| A search box over that row on More, for what its cards hold | built | #1997 |
| The bot list's rows as the drawer has them: every pinned bot on top, a second line only for work and what waits | built | #1924 |
| The drawer itself: its gesture, its header, rows that keep their place while it is open | built | #1910 |
| Bots opens on the last chat, with the bot list in the drawer | building | |
| The thread list's rows as the bot list has them | built | #1987 |
| A thread's top right as it was before #1915 | built | #1945 |
| Threads the same way as Bots, on the iPhone: the last thread, its list in the drawer with ＋ over it | building | |
| The same on Android | building | |
| A new thread's choices: who and where (computer, folder, worktree) over the box, what in it | built | #1970 |
| The tabs give way while the user types or reads back | building | |
| A call goes on across tabs, chats and threads, its bar at the top of every page | building | |
| The message box is one row until it is written in | building | |
| The list stands beside the page where the window is wide enough for both, on an iPad and a tablet | building | |
| What all this replaces is taken out | open | |

## Open decisions

None.

## Not doing

- Plan mode on a new thread: neither phone has it on that page today, and it needs a design of its own.
- Cards the user picks or moves: four fit on one screen, and a fixed place is found without looking.
- The desktop's and the terminal's navigation: both have room for their lists.
