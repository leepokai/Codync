---
description: Read when changing the phones' row of tabs, the drawer (its swipe, its bar, when a list may move), the list beside the page on a wide window, what the Bots or the Threads tab opens on, what stands at the top right of a thread, where a call's bar stands, what the Account sheet holds, or when a page opens empty on iPhone. The bot list's rows and the More tab have pages of their own.
---

# Phone navigation

How the iPhone and Android apps are moved around in, one section for each part as it is built. What comes next: [the plan](../../plans/phone-navigation.md).

## Contents

- [The row of tabs](#the-row-of-tabs)
- [The drawer](#the-drawer)
- [The bot list](#the-bot-list)
- [A wide window](#a-wide-window)
- [Bots](#bots)
- [Threads](#threads)
- [A thread's page](#a-threads-page)
- [A call](#a-call)
- [The Account sheet](#the-account-sheet)
- [More](#more)

## The row of tabs

**Bots**, **Threads** and **More** are three icons in a row of the app's own at the bottom, with no names and no bar behind them, so it can stand low under the thumb. Code: `TabRow.swift` on iPhone, over the system's `TabView`, whose bar stays hidden: `TabView` still keeps each tab's place. On Android `TabRow` in the `design` module.

- **Size.** Three places of 86 by 52, wider and higher than what is drawn so a thumb finds them. Each has a ground of 64 by 40, a capsule in `fieldStrong` that slides to the chosen tab (with less motion it is there at once). The ground ends 26 from the bottom of an iPhone's screen, 14 where the phone keeps nothing free there; on Android 6 above the gesture handle or the three buttons.
- **Symbols.** `bot` at 26, `checklist` at 20, `circle.grid.2x2` at 21 on iPhone; on Android each in a box of 26, which draws them as large. Material has no four circles: Android's are our own drawables, in the lines of the bot mark. Secondary ink; the chosen one in the text's ink, bolder or filled. They keep their size at large text sizes, as a system bar's do: on iPhone touch and hold shows the tab large with its name.
- **Its [dot](../notification-dots.md)** is 9 across in a ring of the page's color. The tab in front has none: its page shows what it would say. On More the Bots tab speaks only for the bot it shows, since the drawer's button there speaks for the others.
- **Room.** A page scrolls clear of the row and of the fade over it (`overTabRow` on iPhone, put on every page of a stack, also on one another page pushes: on the stack itself it gives its pages no room; `barSpace` on Android). The page's own color stands behind the row and the 32 above it fade into that, so nothing runs under an icon: a wash and no blur, since it is drawn with every step of a scroll. A request for access that still waits stands right over the row, on Bots and Threads over the message box, on More's first page over [its search box](phone-more.md), and in the open drawer under its list.
- **It gives way**, sliding down and fading (only fading with less motion), under a page opened from the chat or the thread a tab shows, which has its own way back at the top, while a keyboard is up, and while that chat or thread is [read back](#reading-back). The pages behind the four cards keep it.
- **Under a finger** the ground goes along with it, on iPhone as a lens, and the page changes only as the finger lifts. What it does, and why no part of the system's is used: [a finger on the row of tabs](phone-tab-lens.md).
- **A tap on the tab in front** goes back to its first page; there already, Bots goes to the chat's newest message, Threads gives [a new thread](#threads) and More goes to the start of its cards, or of what its search found.
- **On an iPad** the system's bar of tabs stays where it is, along the top with the tabs' names and dots, and there is no row at the bottom (`horizontalSizeClass` is `regular`; a narrow window beside another app has the row, as a phone). It gives way to a page over a chat or a thread, as the row does, but neither to a keyboard nor to [reading back](#reading-back).
- **An iPhone never gets that bar.** A large one held sideways, which only the screen viewer allows, would count as wide too: `CodyncApp.swift` keeps every iPhone `compact`.
- VoiceOver and TalkBack read a tab bar: each tab's name, whether it is chosen, and what its dot means.

### Reading back

A chat or a thread moved more than 26 back, over 90 from its end, sends the row away and the message box down by its 52, for a taller page to read on: the box then ends 28 above the end of an iPhone's screen, 16 where the phone keeps nothing free there. Moved 26 down again, at its newest message, with a keyboard or with another tab, the row is back (`ReadingBack` on both phones).

- **The conversation stays**: only the box moves, over the same end of the list, so nothing shifts under the finger. *Jump to latest* comes down with the box.
- **Only the reader's own way counts.** A row that gets its height moves the list too, and a reply that grows its end; counted, they had the row come and go under a resting finger. Nor does an iPhone's list count that springs back from a pull past its first message. With VoiceOver or TalkBack on, the row stays where it was heard, whatever scrolls.
- **A page over the chat brings the row back, a sheet leaves it away.** A thread opened from a chat is a page on the iPhone and a sheet on Android, so the two differ once it closes (from the code, not yet walked).
- **A Maestro flow** that scrolled a chat back scrolls on a little before it taps a tab (`apps/maestro/tab-start.yaml`).

## The drawer

The bot list lies under the page at its left on **Bots** and **More**, the thread list on **Threads**. A swipe to the right anywhere on the tab's first page moves the page aside, and so does the button at its top left (`DrawerButton`), two lines with the [dot](../notification-dots.md) of the bots or threads the tab doesn't show. Code: `Drawer` says where the page stands, `DrawerStage` draws page and lists and `DrawerSwipe` hears the finger (`Drawer/` in `CodyncUI` on iPhone, files of the same names in the Android app); `BotListView` and `ThreadListView` are the lists. Each stays where it was scrolled to, and one takes the other's place only while the drawer is shut. In a [wide window](#a-wide-window) there is no drawer.

- **The page** moves as a whole, round at its left corners (50, close to the phone's own) under a veil of `fieldStrong` that comes with it: no shadow, which would be drawn again at every step. The drawer is 354 wide, or 44 less than a narrow screen: a tap on what is left of the page closes it.
- **The swipe** counts once it is clearly more across than down (1.15 times), and is judged by where it would come to rest (its place plus 0.42 of its speed), never by a speed it must reach. Past its end the page gives only a little. A finger takes over a page on its way, and the spring that ends a swipe (0.36 s, no bounce) starts at the finger's speed. Once some of the drawer shows, a swipe either way moves the page, also one that begins on the list.
- **Whose a swipe is.** A table or a block of code scrolled along takes it until it is back at its start; on iPhone one that begins within 24 points of the screen's edge is the drawer's all the same. What else moves sideways under a finger says so with `keepsSwipes()`, as a sound's bar does. Words being edited keep theirs, as a system slider does on iPhone. Over a tab's first page a swipe is Back. On Android both edges of the screen are the system's own Back (with its three buttons they are the drawer's too), a finger that rests as long as touch and hold lifts what is under it instead, and what scrolls sideways uses `scrollsAcross`, which a lint rule asks for. Known gap on Android: the fields of a chat's request card (`PlainInput`) don't keep a swipe on their words.
- **Rows stay where they are while it is open** (`HeldRows`): a new message or another status changes what a row says, and its place at the next opening ([the thread list](#threads) sooner). What the user does shows at once, and so does a bot that comes or goes. With **Group by status** on, a bot also stays under the heading it stood under, which counts it, and a move goes among that heading's rows (`HeldStatuses`). Why: a finger lands a moment after the eye picked the row, and hit the one that slid under it. A bot dragged, or moved a step with VoiceOver or TalkBack, goes among the rows as they show (`MergedRoster` on iPhone, `heldOrder` on Android). Once **Sort by last active** is switched in the open list, messages move its rows until it closes, on iPhone only until the next other change in it (a pin, a fold, a bot that comes).
- **The chat or the thread behind it isn't read while it is open** (`standsAside`, `LocalStandsAside` on Android): a reply that comes then keeps its dot until the page is back. Nor is one under the page opened over it, or a chat that another takes the place of.
- **What a link, an alert or a shortcut opens** closes it, and with it what was opened from the list (an editor, a name being typed), which would stand over the page asked for.
- **Its bar** (`DrawerHeader`) has the account, the title over how the computers are connected, and the computers to show, Search and New on one glass. Ours: the system's bar drops the title in this width. A search (`SearchBox`) takes the bar's place, and the list the whole screen. On Android they are three round buttons of 44 with the title in the middle, and on a phone 320 wide the account is its picture alone: the title would be cut.
- **What moves by itself rests while the drawer is closed** (`standsStill`, `LocalStandsStill` on Android): a list laid out under the page would go on drawing its avatars.
- **Less motion and screen readers.** With less motion asked for the page changes places at once, and a finger still takes it along. VoiceOver and TalkBack read the open drawer or the page, never both, and the page only once it is back in its place; what is left of the page is one button, **Close**, and VoiceOver's escape gesture closes the drawer too.
- **Back on Android** closes a menu, then a search in the drawer, then the drawer, then Find in the chat, then the page on top.

`drawer_used` says which list it had, what opened it and what closed it ([events](../../reference/analytics-events.md)).

## The bot list

What the drawer holds on **Bots** and **More**: what a row says and what it leaves out, in which order they stand and what the filter changes have [their own page](phone-bot-list.md).

## A wide window

Where a page as wide as a phone's (390) fits beside the list, the two stand side by side: the list's 354, a line, then the page, with the tabs (an iPad's along its top, an Android tablet's at its bottom) and a call's bar on it. That takes a window of 744, as wide as an iPad mini held upright, and 480 high, what a keyboard covers included (`Drawer.stands`): a phone on its side, as it lies under the screen viewer, has the width and none of the room.

- **Nothing opens or closes**: no button at the page's top left (on Android its place stays, or a title would leave the page's middle), no swipe and no veil, and VoiceOver and TalkBack read the list and the page. A link that leads to another page still closes what the list has open over the screen (`Drawer.isLeft`). The list is the tab's, the bots on Bots and More, the threads on Threads, and a search in it keeps to its width.
- **Both lists catch up** 10 seconds after the last touch, as [the thread list](#threads) does in a drawer: nobody closes this one.
- **Nothing is there twice.** A request for access that waits is on the page alone; [what has to be known first](#bots), and how to make the first bot, in the list alone. A pin made on Workflows shows in the list at once.
- **A page's columns** go by its own width, never the window's, of which the list has a part: on iPhone `isWidePage`, from 640 on, in place of `horizontalSizeClass`; on Android each page measures its room (`BoxWithConstraints`).
- **Made narrow** the window has the drawer again, shut. What the list had open goes: a search, and on an iPad also an editor with what was typed in it (read in the code, not yet tried on one).

`sidebar_shown` counts the windows that have it. The list is no `screen_viewed` there, or every start would count one.

## Bots

The tab shows a chat, not a list: the bot's used last (`lastBot`, kept for each account), or the list's first when there is none or its bot is gone. Two bots' own conversation is only read, so it never counts as the last chat. A computer the list shows that still sends its bots is waited for, since any of them may lead the list; one that can't be reached is not, as in [the list](phone-bot-list.md). What a notification, a link, a widget or a shortcut opens takes its place there, and a page that stood over the chat closes. Where it is the chat that shows already, Android opens it anew at its newest message and closes its sheet, and the iPhone leaves it where the user was reading. Before there is a bot it offers to make the first one, or shows the update a computer waits for.

**What has to be known first** stands under the chat's title (`NoticesOverChat`), so nobody has to open the drawer for it, where it stands too (in a [wide window](#a-wide-window) the list beside the chat has it alone): a newer version of this app, and every other shown computer that waits for an update. The chat's own computer says so in the message box's place, and that this app is the one too old is said once. They take 320 at most, more of them scroll, and they give way to a keyboard.

**A computer removed from this phone** leaves *This computer was removed* where its chat was, with the button to the list, until another chat is chosen or another computer added. Why: that chat was taken away, and another bot's in its place would look like a mistake. The same computer added again brings its chat back; the next launch opens with the list's first.

**A page over the chat** (one of its threads, or two bots' conversation) stays there while another tab is in front, and closes when something opens a bot's chat. On iPhone it closes then, never behind the other tab: iOS doesn't finish closing a page on a `NavigationStack` that isn't on the screen, and the next page opened on it is empty but for Back, however the two changes are ordered or animated (iOS 27.2; [what was tried](https://github.com/leepokai/Codync/pull/1954)). So another chat brings a stack of its own (`.id` in `BotsTab`), and `apps/maestro/thread-header.yaml` walks away from a covered chat and back to it. Expect the same of every other stack; Android has none: `NavStack` draws the pages from the app's state.

**What was asked for once** ends with the chat it was asked in: a call from a shortcut that still waits for its computer is dropped once another chat or tab is in front. Android hands the app its first link again long after, on the way back from Recents; a bot's chat isn't opened by it a second time (`happenedOnce`), a workflow or a thread is. Only a unit test holds that so far (`ReplayedIntentTest`): nobody has walked it on a phone.

## Threads

The tab shows a thread, not a list: the one opened last (`lastThread`, kept for each account), or a new one when there is none. Code: `AccountStore+Threads.swift`, `ThreadsTab.swift` and `NewThreadView.swift` on iPhone, `ThreadsPlace.kt`, `ThreadsTab.kt` and `NewThread.kt` on Android.

- **A new one** comes from the ＋ over the list, with the keyboard up; and from a second tap on the tab, without it, since a thumb down there may only be looking. Where nothing can start one that tap does nothing, so the thread stays. A tap beside its box or a drag down puts [the keyboard](phone-keyboard.md) away, and the row of tabs is back. Left without a word it gives its place back to the last thread. With words in it it stays, also when the app is closed. Once sent, the thread shows in its place as soon as it runs, or after 10 seconds as one that waits.
- **A thread this phone doesn't have yet** (the last one after a start, a notification's) is looked for in what its computer sends, then among its older ones, behind a spinner. Only a computer that says it is gone gives it up (`thread_gone`), and a new thread takes its place; one that can't be reached leaves it waited for. Where the thread a notification names shows already, Android opens it anew at its newest message, without its sheet, as it does [a chat](#bots).
- **Its bar** has the drawer's button in the place of a pushed thread's Back; the rest is [a thread's page](#a-threads-page)'s.
- **The list's rows** ([what they show](../ui-conventions.md#desktop-conversation-details)) have the bot list's margins, headings and ground: the thread that shows is on one, its title semibold as where there is a dot. Code: `ThreadList.swift`; `ThreadListLines.kt`, which says line by line what the list shows.
- **The list catches up only when nobody touches it.** Threads start, ask and finish all the time, so its rows keep their places while the drawer is open too, but someone may keep it open for minutes: 10 seconds after the last touch the new threads come in and the order is right again. What the user changes in the filter menu shows at once, and older threads join at its end as the finger gets there. What a search found isn't held: it is sorted by when a thread began, which never changes.
- **A question asked in a bot's chat** has no thread of its own: its row opens that chat.

## A thread's page

What can be seen of a thread stays in sight at its top right, on every phone and wherever the page was opened: its pull request's state on a glass button of its own, then one glass capsule with its plan, **Try again**, its account's usage as a ring, and **⋯**, each only where the thread has it. None of them moves into ⋯ or over the message box: of what a thread has open, only its bot's browser stands there. The title takes the room they leave; an iPhone whose bar has none for it shows it on a line of its own under the bar ([the title on the phones](../../features/work/in-the-apps.md#a-threads-page)). There is no ＋ among them: [a new thread](new-thread.md) starts from the list, or from a second tap on the tab. What each says, and all of ⋯: [a thread's header](../../features/work.md#a-threads-header); which of its rows a place leaves out: [a thread's page](../../features/work/in-the-apps.md#a-threads-page).

## A call

A [call](../../features/voice-call.md) is the account's, not the chat's it began in (`AccountStore.call` on iPhone, `LocalCall` on Android): another tab, chat or thread leaves it alone. It ends with its bot, its computer or its account.

- **Its bar** is at the top of every page (`CallBarSlot`): floating over a chat, a thread and a new one, where the messages run under it, and in a place of its own under the title everywhere else, where it would cover the first row. A sheet has none, since the page under it does.
- **The bot on it** leads back to its chat, and there nowhere. While it speaks a tap cuts it short on every page: whoever taps then wants quiet first.
- **One call at a time.** Another bot's chat has its **Call** as ever, which ends the call under way and begins its own; only the chat of the bot on the call has none. A call that a shortcut asks for ends the iPhone's present one too; Android opens that chat and stays on the call it has.

`voice_call_left_chat` counts the calls that were taken along ([events](../../reference/analytics-events.md)).

## The Account sheet

The avatar in the drawer's bar opens it: **Settings**, **Computers** and **Scan a computer's code** in one group, then who is signed in, the other accounts, and **Sign out** and **Delete account**. Settings (this phone's own) and Computer management (each computer's, behind **Computers**) are pages pushed in the sheet, each with the system's Back. **State** (behind **Show status**) and **Usage** (behind **Usage limits**) stay sheets of their own over Settings, each with its Close.

A list's filter menu (**Manage computers**), `codync://computers` and `codync://usage` open Computer management and Usage as sheets of their own, over the tab in front, which stays as it was. What a link, an alert, a widget or a shortcut opens on a tab closes these sheets first (`AppStore.replaceSheets`): it would open under them. A sheet still on its way up arrives before that, since iOS never draws a page pushed under it meanwhile. What a page itself had open over the screen (a bot's details, a picture, a question) closes as another tab comes in front of it, and what a row of the drawer's list opened closes with the drawer (`standsBehind`).

## More

The third tab holds what a computer has beside its bots, on four cards: [its own page](phone-more.md).
