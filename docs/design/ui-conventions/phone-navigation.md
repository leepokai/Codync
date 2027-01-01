---
description: Read when changing the rows of the phones' bot or thread list, their row of tabs, their drawer (how its page moves, which swipes are its own, why its rows keep their places), what stands at the top right of a thread, how a link closes an open chat, what the Account sheet holds, the More tab or one of its cards, how those pick their computer, or when a page opens empty on iPhone.
---

# Phone navigation

How the iPhone and Android apps are moved around in, one section for each part as it is built. What comes next: [the plan](../../plans/phone-navigation.md).

## The bot list

What the Bots tab opens on. A row says who is there, and more only while there is something to know: the chat behind it has the rest. Code: `BotListView.swift`, `BotRow.swift` and `DrawerRow.swift` on iPhone, `RosterList.kt` and `DrawerRow.kt` on Android, the last named for the drawer the list moves into.

- **A row** is a mark of 34, the name (a pinned bot's pin before it) and sometimes a second line, the most pressing thing first: the bot needs the user (amber, behind its moving mark), it works or [has work](../../features/work/in-the-apps.md#every-bots-work), its last turn failed (the chat's last message in danger ink, the user's own where the agent said nothing), or its chat has no message yet (its agent and folder, or how many bots a group has). A chat that only has messages has no second line, and no bot's row says a time. The name is semibold where there is a [dot](../notification-dots.md). The ground under a held row stands 8 from the edge, with corner `m` (`l` on Android); at the accessibility text sizes the words wrap.
- **A pinned workflow's row** says where it runs and its short id, then how its run stands or its last one went and when. It ends in an arrow, since it opens a page. While its run waits for the user it has the amber dot, and the words that say the same are hidden from VoiceOver and TalkBack, or they would say it twice.
- **Pinned** comes first: the workflows of every shown computer, then their bots, each computer's in its own order. They stay in sight while their computer is folded, whose dot then speaks for its other bots. The bots right under this section have the **Bots** label when they have no heading of their own, or they would read as pinned too.
- **A computer's heading** has the symbol of its route at the end, Wi-Fi or a cloud, and words only while it isn't simply online (*Connecting…*, *Offline*, *Updating…*): the symbol says that, and VoiceOver and TalkBack say *Online*. While it can't be reached its bots and pinned workflows are faint too: what they say was last known before. One that is asleep or updating only says so.
- **Before there is a bot** it offers to make the first one, or leads to Computers. While a computer it shows still sends its bots it only shows that it loads (`awaitsBots`): nobody knows yet that there is none. One left out of the list isn't waited for. Neither is one that can't be reached, also while it is tried again, or the list would come and go with every attempt. With several computers, *No bots yet* stands by the same rule under the heading of each one without bots.
- **A question about a bot** (Delete, New session) is asked at its row (`RowQuestions`): iOS points the card at the view that asks, and for the whole list that arrow pointed at nothing. Android asks at the bottom of the screen, as it does everywhere (`ConfirmationDialog`).
- **The thread list** on the Threads tab ([what its rows show](../ui-conventions.md#desktop-conversation-details)) has the same margins and headings, and a title is semibold where there is a dot. Code: `ThreadList.swift`; `ThreadListLines.kt`, which says line by line what the list shows, and `ThreadsView.kt`.
- **Known gaps:**
  - VoiceOver reads a bot's name and its dot, not the line under the name, so not that it works or failed: the row's own label stands for all that is in it. TalkBack wasn't tried.
  - With several computers a pinned row doesn't show which one it is on. A bot's spoken name says it; a workflow of no project reads *This computer*, whichever it is.
  - A computer whose copy on the phone starts over while the list is open (`mirror_started_over`) says *No bots yet* until its bots are back, some 50 ms on a simulator. On iPhone only another host database does that, on Android also a host whose revision went back.

## The row of tabs

**Bots**, **Threads** and **More** are three icons in a row of the app's own at the bottom, with no names and no bar behind them, so it can stand low under the thumb. Code: `TabRow.swift` on iPhone, over the system's `TabView`, whose bar stays hidden: `TabView` still keeps each tab's place. On Android `TabRow` in the `design` module.

- **Size.** Three places of 86 by 52, wider and higher than what is drawn so a thumb finds them. Each has a ground of 64 by 40, a capsule in `fieldStrong` that slides to the chosen tab (with less motion it is there at once). The ground ends 26 from the bottom of an iPhone's screen, 14 where the phone keeps nothing free there; on Android 6 above the gesture handle or the three buttons.
- **Symbols.** `bot` at 26, `checklist` at 20, `circle.grid.2x2` at 21 on iPhone; on Android each in a box of 26, which draws them as large. Material has no four circles: Android's are our own drawables, in the lines of the bot mark. Secondary ink; the chosen one in the text's ink, bolder or filled. They keep their size at large text sizes, as a system bar's do: on iPhone touch and hold shows the tab large with its name.
- **Its [dot](../notification-dots.md)** is 9 across in a ring of the page's color.
- **Room.** A page scrolls clear of the row and of the fade over it (`overTabRow` on iPhone, put on every page of a stack, also on one another page pushes: on the stack itself it gives its pages no room; `barSpace` on Android). The page's own color stands behind the row and the 32 above it fade into that, so nothing runs under an icon: a wash and no blur, since it is drawn with every step of a scroll. A request for access that still waits stands right over the row.
- **It gives way**, sliding down and fading (only fading with less motion), under a chat or a thread, which have their own way back at the top, and while a keyboard is up. The pages behind the four cards keep it.
- **A tap on the tab in front** goes back to its first page; there already, to the start of its list.
- **On an iPad** the system's bar of tabs stays where it is, along the top with the tabs' names and dots, and there is no row at the bottom (`horizontalSizeClass` is `regular`; a narrow window beside another app has the row, as a phone). It gives way as the row does, but not to a keyboard.
- **An iPhone never gets that bar.** A large one held sideways, which only the screen viewer allows, would count as wide too: `CodyncApp.swift` keeps every iPhone `compact`.
- VoiceOver and TalkBack read a tab bar: each tab's name, whether it is chosen, and what its dot means.

## The Account sheet

The avatar at the top left of every tab's first page opens it: **Settings**, **Computers** and **Scan a computer's code** in one group, then who is signed in, the other accounts, and **Sign out** and **Delete account**. Settings (this phone's own) and Computer management (each computer's, behind **Computers**) are pages pushed in the sheet, each with the system's Back. **State** (behind **Show status**) and **Usage** (behind **Usage limits**) stay sheets of their own over Settings, each with its Close.

A list's filter menu (**Manage computers**), `codync://computers` and `codync://usage` open Computer management and Usage as sheets of their own, over the tab in front, which stays as it was. What a link, an alert, a widget or a shortcut opens on a tab closes these sheets first (`AppStore.replaceSheets`): it would open under them. A sheet still on its way up arrives before that, since iOS never draws a page pushed under it meanwhile.

## More

The third tab (`circle.grid.2x2`) holds what a computer has beside its bots: four cards in two columns, **Workflows**, **Browser**, **Network** and **Extensions** (agents, connectors and skills, by the name and the four squares they have on every client), each pushing its page over them. The tab has a name and a mark of its own, since Extensions is one of the four. The ⋯ of a thread and of a few pages is called More too: a test finds the tab by its id, `tab-more`. Its bar is the Bots tab's, with the account button at the leading end. Code: `ExtensionsTab.swift` on iPhone, `ExtensionsTab.kt` on Android; the pages keep their own files.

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

**Links** land on the page with the cards under it, so Back always leads to them: a pinned workflow (and on iPhone `codync://workflows`; Android has no such link) on Workflows (and that workflow, at the run or step they name), a workflow's notification on its run, `codync://plugins` on the agents, connectors and skills. The same workflow link or notification opened again leads there again, also from a page opened over it. An account that is left takes the pages and the picked computer with it. A chat that is open closes first: [leaving a chat by a link](#leaving-a-chat-by-a-link).

**Workflows** adds Search to its bar (a title that holds the words, or an id that starts with them; **No results** when none do) and has no New: a workflow is made and changed on a computer. Touch and hold pins one on the bot list. **Extensions** opens with a card of what this computer has: **Connectors & skills** and **Credentials**. **Network** is there for every computer, also without a network, and says so.

**A card and the page behind it share a name.** So a Maestro flow opens a card by its id, made of its English name (`card-workflows`, `card-browser`, `card-network`, `card-extensions`; `apps/maestro/subflows/extension.yaml` taps it), and one that opens Extensions by its link waits for *Credentials*, which no card says.

## The drawer

A list lies under the page at its left. A swipe to the right on the page moves it aside, and so does the button at its top left (`DrawerButton`), two lines with the [dot](../notification-dots.md) of what the drawer lists beside what the page shows. Code: `Drawer` says where the page stands, `DrawerStage` draws both and `DrawerSwipe` hears the finger (`Drawer/` in `CodyncUI` on iPhone, files of the same names in the Android app). No screen has one yet: the bot list moves into it with the plan's part *Bots opens on the last chat*, and until then only its tests open it.

- **The page** moves as a whole, round at its left corners (50, close to the phone's own) under a veil of `fieldStrong` that comes with it: no shadow, which would be drawn again at every step. The drawer is 354 wide, or 44 less than a narrow screen: a tap on what is left of the page closes it.
- **The swipe** counts once it is clearly more across than down (1.15 times), and is judged by where it would come to rest (its place plus 0.42 of its speed), never by a speed it must reach. Past its end the page gives only a little. A finger takes over a page on its way, and the spring that ends a swipe (0.36 s, no bounce) starts at the finger's speed. Once some of the drawer shows, a swipe either way moves the page, also one that begins on the list.
- **Whose a swipe is.** A table or a block of code scrolled along takes it until it is back at its start; on iPhone one that begins within 24 points of the screen's edge is the drawer's all the same. What else moves sideways under a finger says so with `keepsSwipes()`, as a sound's bar does. Words being edited keep theirs, as a system slider does on iPhone. Over a tab's first page a swipe is Back. On Android both edges of the screen are the system's own Back (with its three buttons they are the drawer's too), a finger that rests as long as touch and hold lifts what is under it instead, and what scrolls sideways uses `scrollsAcross`, which a lint rule asks for. Known gap on Android: only `PlainTextField` and the message box keep a swipe on words being edited, so the fields of a chat's request card (`PlainInput`) don't.
- **Rows stay where they are while it is open** (`HeldRows`): a new message or another status changes what a row says, and its place at the next opening. What the user does (drag, pin, fold, filter, search) shows at once, and so does a row that comes or goes. Why: a finger lands a moment after the eye picked the row, and hit the one that slid under it.
- **Its bar** (`DrawerHeader` on iPhone) has the account, the title over a line about the list, and its buttons on one glass. Ours: the system's bar drops the title in this width. A search (`SearchBox`) takes the bar's place, and the list the whole screen.
- **What moves by itself rests while the drawer is closed** (`standsStill`, `LocalStandsStill` on Android): a list laid out under the page would go on drawing its avatars.
- **Less motion and screen readers.** With less motion asked for the page changes places at once, and a finger still takes it along. VoiceOver and TalkBack read the open drawer or the page, never both; what is left of the page is one button, **Close**, and VoiceOver's escape gesture closes the drawer too.
- **Back on Android** closes a menu, then a search in the drawer, then the drawer, then the page on top.

`drawer_used` says what opened it and what closed it ([events](../../reference/analytics-events.md)).

## A thread's page

What can be seen of a thread stays in sight at its top right, on every phone and wherever the page was opened: its pull request's state on a glass button of its own, then one glass capsule with its plan, **Try again**, its account's usage as a ring, and **⋯**, each only where the thread has it. None of them moves into ⋯ or over the message box: of what a thread has open, only its bot's browser stands there. The title takes the room they leave; an iPhone whose bar has none for it shows it on a line of its own under the bar ([the title on the phones](../../features/work/in-the-apps.md#a-threads-page)). There is no ＋ among them: a new thread starts from the list. What each says, and all of ⋯: [a thread's header](../../features/work.md#a-threads-header); which of its rows a place leaves out: [a thread's page](../../features/work/in-the-apps.md#a-threads-page).

## Leaving a chat by a link

A notification, a link or a widget can show another tab while a chat is open: More (a workflow, `codync://plugins`) or Threads (a thread's notification). Both phones close the chat as they show that tab.

On iPhone the chat is a page on the Bots tab's `NavigationStack`, and iOS never finishes closing a page on a stack that is no longer on the screen: the next chat opened there was empty but for Back, however the two changes were ordered or animated (iOS 27.2; [what was tried](https://github.com/leepokai/Codync/pull/1954)). So `RootView` gives the tab a new stack (`botsStack`) each time its chat closes behind another tab. A chat that closes with the Bots tab in front, by Back or because its bot was deleted, keeps the stack. `apps/maestro/thread-header.yaml` walks this with Extensions' link. Expect the same of any other stack that has a page closed behind another tab (not tried). Android has no such stack: `NavStack` draws the chat from the app's state.

Known limits, both on iPhone:

- **The Bots list starts over** with its stack: it is at its top, and its search is closed. After Back both are as they were, and on Android after a link too (read in the code).
- **An iPad's bar of tabs may stay over a chat** that opens about 0.2 s after Extensions' link: the system's bar did on iPhones, while they had it, from the second time on that a link led away. Not tried on an iPad; the app's own row doesn't stay (3 of 3 on a simulator). A flow can be that quick, a person can't.
