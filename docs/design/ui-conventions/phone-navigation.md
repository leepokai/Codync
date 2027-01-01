---
description: Read when changing the phones' row of tabs, the drawer with the bot or the thread list (its swipe, bar and rows), what the Bots or the Threads tab opens on, what stands at the top of a thread, where a call's bar stands, when a list may move, what the Account sheet holds, the More tab (its cards, its search, how each picks its computer), or when a page opens empty on iPhone.
---

# Phone navigation

How the iPhone and Android apps are moved around in, one section for each part as it is built. What comes next: [the plan](../../plans/phone-navigation.md).

## Contents

- [The row of tabs](#the-row-of-tabs)
- [The drawer](#the-drawer)
- [The bot list](#the-bot-list)
- [Bots](#bots)
- [Threads](#threads)
- [A thread's page](#a-threads-page)
- [A call](#a-call)
- [The Account sheet](#the-account-sheet)
- [More](#more)

## The row of tabs

**Bots**, **Threads** and **More** are three icons in a row of the app's own at the bottom, with no names and no bar behind them, so it can stand low under the thumb. Code: `TabRow.swift` on iPhone, over the system's `TabView`, whose bar stays hidden: `TabView` still keeps each tab's place. On Android `TabRow` in the `design` module.

- **Size.** Three places of 86 by 52, wider and higher than what is drawn so a thumb finds them. Each has a ground of 64 by 40, a capsule in `fieldStrong` that slides to the chosen tab. The ground ends 26 from the bottom of an iPhone's screen, 14 where the phone keeps nothing free there; on Android 6 above the gesture handle or the three buttons.
- **Symbols.** `bot` at 26, `checklist` at 20, `circle.grid.2x2` at 21 on iPhone; on Android each in a box of 26, which draws them as large. Material has no four circles: Android's are our own drawables, in the lines of the bot mark. Secondary ink; the chosen one in the text's ink, bolder or filled. They keep their size at large text sizes, as a system bar's do: on iPhone touch and hold shows the tab large with its name.
- **Its [dot](../notification-dots.md)** is 9 across in a ring of the page's color. The tab in front has none: its page shows what it would say. On More the Bots tab speaks only for the bot it shows, since the drawer's button there speaks for the others.
- **Room.** A page scrolls clear of the row (`overTabRow` on iPhone, put on every page of a stack, also on one another page pushes: on the stack itself it gives its pages no room; `barSpace` on Android). The page's own color stands behind the row and the 32 above it fade into that, so nothing runs under an icon: a wash and no blur, since it is drawn with every step of a scroll. A request for access that still waits stands right over the row, on Bots and Threads over the message box, and in the open drawer under its list.
- **It gives way**, sliding down and fading (only fading with less motion), under a page opened from the chat or the thread a tab shows, which has its own way back at the top, while a keyboard is up, and while that chat or thread is [read back](#reading-back). The pages behind the four cards keep it.
- **A tap on the tab in front** goes back to its first page; there already, Bots goes to the chat's newest message and Threads gives [a new thread](#threads).
- **On an iPad** the system's bar of tabs stays where it is, along the top with the tabs' names and dots, and there is no row at the bottom (`horizontalSizeClass` is `regular`; a narrow window beside another app has the row, as a phone). It gives way as the row does, but not to a keyboard.
- VoiceOver and TalkBack read a tab bar: each tab's name, whether it is chosen, and what its dot means.

### Reading back

A chat or a thread moved more than 26 back, over 90 from its end, sends the row away and the message box down by its 52, for a taller page to read on: the box then ends 28 above the end of an iPhone's screen, 16 where the phone keeps nothing free there. Moved 26 down again, at its newest message, with a keyboard or with another tab, the row is back (`ReadingBack` on both phones).

- **The conversation stays**: only the box moves, over the same end of the list, so nothing shifts under the finger. *Jump to latest* comes down with the box.
- **Only the reader's own way counts.** A row that gets its height moves the list too, and a reply that grows its end; counted, they had the row come and go under a resting finger. Nor does a scroll by VoiceOver or TalkBack count, for which the tabs stay where they were heard.

## The drawer

The bot list lies under the page at its left on **Bots** and **More**, the thread list on **Threads**. A swipe to the right anywhere on the tab's first page moves the page aside, and so does the button at its top left (`DrawerButton`), two lines with the [dot](../notification-dots.md) of the bots or threads the tab doesn't show. Code: `Drawer` says where the page stands, `DrawerStage` draws page and lists and `DrawerSwipe` hears the finger (`Drawer/` in `CodyncUI` on iPhone, files of the same names in the Android app); `BotListView` and `ThreadListView` are the lists. Each stays where it was scrolled to, and one takes the other's place only while the drawer is shut.

- **The page** moves as a whole, round at its left corners (50, close to the phone's own) under a veil of `fieldStrong` that comes with it: no shadow, which would be drawn again at every step. The drawer is 354 wide, or 44 less than a narrow screen: a tap on what is left of the page closes it.
- **The swipe** counts once it is clearly more across than down (1.15 times), and is judged by where it would come to rest (its place plus 0.42 of its speed), never by a speed it must reach. Past its end the page gives only a little. A finger takes over a page on its way, and the spring that ends a swipe (0.36 s, no bounce) starts at the finger's speed. Once some of the drawer shows, a swipe either way moves the page, also one that begins on the list.
- **Whose a swipe is.** A table or a block of code scrolled along takes it until it is back at its start; on iPhone one that begins within 24 points of the screen's edge is the drawer's all the same. What else moves sideways under a finger says so with `keepsSwipes()`, as a sound's bar does. Words being edited keep theirs, as a system slider does on iPhone. Over a tab's first page a swipe is Back. On Android both edges of the screen are the system's own Back (with its three buttons they are the drawer's too), a finger that rests as long as touch and hold lifts what is under it instead, and what scrolls sideways uses `scrollsAcross`, which a lint rule asks for. Known gap on Android: only `PlainTextField` and the message box keep a swipe on words being edited, so the fields of a chat's request card (`PlainInput`) don't.
- **Rows stay where they are while it is open** (`HeldRows`): a new message or another status changes what a row says, and its place at the next opening ([the thread list](#threads) sooner). What the user does (drag, pin, fold, filter, search) shows at once, and so does a bot that comes or goes. Why: a finger lands a moment after the eye picked the row, and hit the one that slid under it. A bot that is dragged, or moved a step with TalkBack, goes among the rows as they show, whatever their messages did meanwhile (`heldOrder` on Android).
- **The chat or the thread behind it isn't read while it is open** (`standsAside`, `LocalStandsAside` on Android): a reply that comes then keeps its dot until the page is back.
- **What a link, an alert or a shortcut opens** closes it, and with it what was opened from the list (an editor, a name being typed), which would stand over the page asked for.
- **Its bar** (`DrawerHeader` on iPhone) has the account, the title over how the computers are connected, and the computers to show, Search and New on one glass. Ours: the system's bar drops the title in this width. A search (`SearchBox`) takes the bar's place, and the list the whole screen. On Android they are three round buttons of 44 with the title in the middle.
- **What moves by itself rests while the drawer is closed** (`standsStill`, `LocalStandsStill` on Android): a list laid out under the page would go on drawing its avatars.
- **Less motion and screen readers.** With less motion asked for the page changes places at once, and a finger still takes it along. VoiceOver and TalkBack read the open drawer or the page, never both, and the page only once it is back in its place; what is left of the page is one button, **Close**, and VoiceOver's escape gesture closes the drawer too.
- **Back on Android** closes a menu, then a search in the drawer, then the drawer, then the page on top.

`drawer_used` says what opened it and what closed it ([events](../../reference/analytics-events.md)).

## The bot list

What the drawer holds. A row says who is there, and more only while there is something to know: the chat behind it has the rest. Code: `BotListView.swift`, `BotRow.swift` and `DrawerRow.swift` on iPhone, `RosterList.kt` and `DrawerRow.kt` on Android.

- **A row** is a mark of 34, the name (a pinned bot's pin before it) and sometimes a second line, the most pressing thing first: the bot needs the user (amber, behind its moving mark), it works or its threads do, its last turn failed (its last words, in danger ink), or nobody has written to it yet (its agent and folder, or how many bots a group has). A chat that only has messages has no second line, and no row says a time. The name is semibold where there is a [dot](../notification-dots.md) and in the row of the chat that shows, which has a ground. A finger's ground stands 8 from the edge with corner `m`; at the accessibility text sizes the words wrap.
- **A pinned workflow's row** says where it runs and its short id, then how its run stands or its last one went and when. It ends in an arrow, since it opens a page.
- **Pinned** comes first: the workflows of every shown computer, then their bots, each computer's in its own order. The bots right under it have the **Bots** label when they have no heading of their own, or they would read as pinned too.
- **A computer's heading** has the symbol of its route at the end, Wi-Fi or a cloud, and words only while it isn't simply online (*Connecting…*, *Offline*, *Updating…*): the symbol says that, and VoiceOver and TalkBack say *Online*. While it can't be reached its bots and pinned workflows are faint too: what they say was last known before. One that is asleep or updating only says so.
- **Before there is a bot** it offers to make the first one, or leads to Computers. While a computer still sends its bots it only shows that it loads (`awaitsBots`): nobody knows yet that there is none. One that can't be reached isn't waited for, also while it is tried again, or the list would come and go with every attempt. With several computers, *No bots yet* stands by the same rule under the heading of each one without bots.
- **A question about a bot** (Delete, New session) is asked at its row (`RowQuestions`): iOS points the card at the view that asks, and for the whole drawer that arrow pointed at nothing. Android asks at the bottom of the screen, as it does everywhere (`ConfirmationDialog`).
- **The filter button** (`line.3.horizontal.decrease`, filled while a computer is left out) has the list's options first, as on the desktop. **Group by computer** is on at first; off, several computers' bots are one list without headings: pinned bots on top, same-named sections as one, a bot dragged freely among every computer's in its band and section (`MergedRoster`: the interleaving is this device's, each computer's own order its host's). **Group by status**, off at first, puts the bots in no section under Needs you, Unread, Working and Idle with counts (`rosterStatus`, the desktop's `botStatusGroup`); a drag stays in its group and moves the bot among that group's places in the order kept (`keepPlaces`). Both are kept on the device (`ListLayout`). **Sort by last active** is the computers' own [Move active bots to the top](../../features/computer-order.md), there while a shown online one has it. `list_layout_changed` tells of each switch. Then come the computers to show, Reconnect and Manage computers.
- **Known gap:** VoiceOver reads a row's name and its dot, not the line under the name, since the row's own label stands for all that is in it. TalkBack wasn't tried.

## Bots

The tab shows a chat, not a list: the bot's used last (`lastBot`, kept for each account), or the list's first when there is none or its bot is gone. Two bots' own conversation is only read, so it never counts as the last chat. A computer that still sends its bots is waited for, since any of them may lead the list; one that can't be reached is not, also while it is tried again, or the page would come and go with every attempt. What a notification, a link, a widget or a shortcut opens takes its place there, and a page that stood over the chat closes. Where it is the chat that shows already, Android opens it anew at its newest message and closes its sheet, and the iPhone leaves it where the user was reading. Before there is a bot it offers to make the first one, or shows the update a computer waits for.

**What has to be known first** stands under the chat's title (`NoticesOverChat`), so nobody has to open the drawer for it, where it stands too: a newer version of this app, and every other shown computer that waits for an update. The chat's own computer says so in the message box's place, and that this app is the one too old is said once. They take 320 at most, more of them scroll, and they give way to a keyboard.

**A computer removed from this phone** leaves *This computer was removed* where its chat was, with the button to the list, until another chat is chosen or another computer added. Why: that chat was taken away, and another bot's in its place would look like a mistake. The same computer added again brings its chat back; the next launch opens with the list's first.

**A page over the chat** (one of its threads, or two bots' conversation) stays there while another tab is in front, and closes when something opens a bot's chat. On iPhone it closes then, never behind the other tab: iOS doesn't finish closing a page on a `NavigationStack` that isn't on the screen, and the next page opened on it is empty but for Back, however the two changes are ordered or animated (iOS 27.2; [what was tried](https://github.com/leepokai/Codync/pull/1954)). So another chat brings a stack of its own (`.id` in `BotsTab`), and `apps/maestro/thread-header.yaml` walks away from a covered chat and back to it. Expect the same of every other stack; Android has none: `NavStack` draws the pages from the app's state.

**What was asked for once** ends with the chat it was asked in: a call from a shortcut that still waits for its computer is dropped once another chat or tab is in front. Android hands the app its first link again long after, on the way back from Recents; a bot's chat isn't opened by it a second time (`happenedOnce`), a workflow or a thread is.

## Threads

The tab shows a thread, not a list: the one opened last (`lastThread`, kept for each account), or a new one when there is none. Code: `AccountStore+Threads.swift`, `ThreadsTab.swift` and `NewThreadView.swift` on iPhone, `ThreadsPlace.kt`, `ThreadsTab.kt` and `NewThread.kt` on Android.

- **A new one** comes from the ＋ over the list, with the keyboard up; and from a second tap on the tab, without it, since a thumb down there may only be looking. A tap beside its box puts the keyboard away, as one on a chat does, and the row of tabs is back. Left without a word it gives its place back to the last thread. With words in it it stays, also when the app is closed. Once sent, the thread shows in its place as soon as it runs, or after 10 seconds as one that waits.
- **A thread this phone doesn't have yet** (the last one after a start, a notification's) is looked for in what its computer sends, then among its older ones, behind a spinner. Only a computer that says it is gone gives it up (`thread_gone`), and a new thread takes its place; one that can't be reached leaves it waited for.
- **Its bar** has the drawer's button in the place of a pushed thread's Back; the rest is [a thread's page](#a-threads-page)'s.
- **The list's rows** ([what they show](../ui-conventions.md#desktop-conversation-details)) have the bot list's margins, headings and ground: the thread that shows is on one, its title semibold as where there is a dot. Code: `ThreadList.swift`; `ThreadListLines.kt`, which says line by line what the list shows.
- **The list catches up only when nobody touches it.** Threads start, ask and finish all the time, so its rows keep their places while the drawer is open too, but someone may keep it open for minutes: 10 seconds after the last touch the new threads come in and the order is right again. What the user changes in the filter menu shows at once, and older threads join at its end as the finger gets there. What a search found isn't held: it is sorted by when a thread began, which never changes.
- **A question asked in a bot's chat** has no thread of its own: its row opens that chat.

## A thread's page

What can be seen of a thread stays in sight at its top right, on every phone and wherever the page was opened: its pull request's state on a glass button of its own, then one glass capsule with its plan, **Try again**, its account's usage as a ring, and **⋯**, each only where the thread has it. None of them moves into ⋯ or over the message box: of what a thread has open, only its bot's browser stands there. The title takes the room they leave; an iPhone whose bar has none for it shows it on a line of its own under the bar ([the title on the phones](../../features/work/in-the-apps.md#a-threads-page)). There is no ＋ among them: a new thread starts from the list, or from a second tap on the tab. What each says, and all of ⋯: [a thread's header](../../features/work.md#a-threads-header); which of its rows a place leaves out: [a thread's page](../../features/work/in-the-apps.md#a-threads-page).

## A call

A [call](../../features/voice-call.md) is the account's, not the chat's it began in (`AccountStore.call` on iPhone, `LocalCall` on Android): another tab, chat or thread leaves it alone. It ends with its bot, its computer or its account.

- **Its bar** is at the top of every page (`CallBarSlot`): floating over a chat, a thread and a new one, where the messages run under it, and in a place of its own under the title everywhere else, where it would cover the first row. A sheet has none, since the page under it does.
- **The bot on it** leads back to its chat, and there nowhere. While it speaks a tap cuts it short on every page: whoever taps then wants quiet first.
- **One call at a time.** Another bot's chat has its **Call** as ever, which ends the call under way and begins its own; only the chat of the bot on the call has none. A call that a shortcut asks for ends the iPhone's present one too; Android opens that chat and stays on the call it has.

`voice_call_left_chat` counts the calls that were taken along ([events](../../reference/analytics-events.md)).

## The Account sheet

The avatar in the drawer's bar opens it: **Settings**, **Computers** and **Scan a computer's code** in one group, then who is signed in, the other accounts, and **Sign out** and **Delete account**. Settings (this phone's own) and Computer management (each computer's, behind **Computers**) are pages pushed in the sheet, each with the system's Back. **State** (behind **Show status**) and **Usage** (behind **Usage limits**) stay sheets of their own over Settings, each with its Close.

A list's filter menu (**Manage computers**), `codync://computers` and `codync://usage` open Computer management and Usage as sheets of their own, over the tab in front, which stays as it was. What a link, an alert, a widget or a shortcut opens on a tab closes these sheets first (`AppStore.replaceSheets`): it would open under them. A sheet still on its way up arrives before that, since iOS never draws a page pushed under it meanwhile.

## More

The third tab (`circle.grid.2x2`) holds what a computer has beside its bots: four cards in two columns, **Workflows**, **Browser**, **Network** and **Extensions** (agents, connectors and skills, by the name and the four squares they have on every client), each pushing its page over them. The tab has a name and a mark of its own, since Extensions is one of the four. The ⋯ of a thread and of a few pages is called More too: a test finds the tab by its id, `tab-more`. Its bar has the drawer's button at the leading end. Code: `ExtensionsTab.swift` on iPhone, `ExtensionsTab.kt` on Android; the pages keep their own files.

A card is the agent bubble's ground with corner `xl`, at least 132 high: the name (body, semibold), one line under it and its symbol at the bottom left. The symbols are the text's ink, not a color each: a color there would only decorate, and amber has to stand out. In a window wide enough for a sidebar the four stand in one row; at the accessibility text sizes they are one column, so no name is cut.

The line says what would make somebody open the card, never what the card is for (`ExtensionLine`, the same type with the same tests in both apps):

| Card | Its line |
| --- | --- |
| Workflows | *2 need you* while runs wait for an approval, else how many workflows there are, else *No workflows yet* |
| Browser | *1 needs you* while a page does, else *2 open*, else *No open browsers*, counted over every connected computer |
| Network | *2 of 3 online*, a computer in two networks counted once, else *No network yet* |
| Extensions | *12 installed*, its connectors and skills, else *Nothing installed* |

*Needs you* is amber, with the [dot](../notification-dots.md) at the card's top right. A computer that can't be reached says why on the three cards about it. Until it has answered once, a card whose number would be none says nothing: *Nothing installed* must be true when it is read.

**One computer for three cards.** Workflows, Network and Extensions are one computer's. Its badge at the top right (`ComputerPicker`, a menu of every computer with what is wrong beside one that can't be reached) picks it for all three, on the cards and on those pages, and the line under the title names it. A computer whose workflow waits for an approval says *Needs you* in that menu, and while it isn't the one shown, the badge has the amber dot: the tab's dot counts the runs of every computer, so something on the page has to say where. With one computer there is no badge, and the cards' title stands alone. It starts on the computer used last, as Usage does. Browser has no badge: it lists every computer's, each in a card of its own, because a page that needs the user can be on any of them.

**Search** is a box on glass (`SearchBox`) where a chat has its message box: 48 high, its end 80 from the bottom of the screen, 8 over the keyboard. Words in it put results in place of the cards, for the picked computer: **Workflows**, **Agents**, **Skills**, then **Connectors**, last because the registry is asked only once typing pauses for 0.3 s and answers late. A row opens what its own list opens. Its × empties the box and puts the keyboard away. `more_searched` says what was opened from it, or that nothing was ([events](../../reference/analytics-events.md)).

**Links** land on the page with the cards under it, so Back always leads to them: a pinned workflow (and on iPhone `codync://workflows`; Android has no such link) on Workflows (and that workflow, at the run or step they name), a workflow's notification on its run, `codync://plugins` on the agents, connectors and skills. The same workflow link or notification opened again leads there again, also from a page opened over it. An account that is left takes the pages and the picked computer with it.

**Workflows** adds Search to its bar (a title that holds the words, or an id that starts with them; **No results** when none do) and has no New: a workflow is made and changed on a computer. Touch and hold pins one on the bot list. **Extensions** opens with a card of what this computer has: **Connectors & skills** and **Credentials**. **Network** is there for every computer, also without a network, and says so.

**A card and the page behind it share a name.** So a Maestro flow opens a card by its id, made of its English name (`card-workflows`, `card-browser`, `card-network`, `card-extensions`; `apps/maestro/subflows/extension.yaml` taps it), and one that opens Extensions by its link waits for *Credentials*, which no card says.
