---
description: Read when changing the phones' row of tabs, what the Account sheet holds (Settings, Computers), the Extensions tab, one of its cards or its search, or how Workflows, Browser, Network and Marketplace pick their computer.
---

# Phone navigation

How the iPhone and Android apps are moved around in, one section for each part as it is built. What comes next: [the plan](../../plans/phone-navigation.md).

## The row of tabs

**Bots**, **Threads** and **Extensions** are three icons in a row of the app's own at the bottom, with no names and no bar behind them, so it can stand low under the thumb. Code: `TabRow.swift` on iPhone, over the system's `TabView`, whose bar stays hidden: `TabView` still keeps each tab's place. On Android `TabRow` in the `design` module.

- **Size.** Three places of 86 by 52, wider and higher than what is drawn so a thumb finds them. Each has a ground of 64 by 40, a capsule in `fieldStrong` that slides to the chosen tab. The ground ends 26 from the bottom of an iPhone's screen, 14 where the phone keeps nothing free there; on Android 6 above the gesture handle or the three buttons.
- **Symbols.** `bot` at 26, `checklist` at 20, `square.grid.2x2` at 21 on iPhone, in boxes of 26, 26 and 25 on Android: drawn as large, since Material keeps more room around its own. Secondary ink; the chosen one in the text's ink, bolder or filled. They keep their size at large text sizes, as a system bar's do: on iPhone touch and hold shows the tab large with its name.
- **Its [dot](../notification-dots.md)** is 9 across in a ring of the page's color.
- **Room.** A page scrolls clear of the row (`overTabRow` on iPhone, put on every page of a stack: on the stack itself it gives its pages no room; `barSpace` on Android). The page's own color stands behind the row and the 32 above it fade into that, so nothing runs under an icon: a wash and no blur, since it is drawn with every step of a scroll. A request for access that still waits stands right over the row.
- **It gives way**, sliding down and fading (only fading with less motion), under a chat or a thread, which have their own way back at the top, and while a keyboard is up. The pages behind the four cards keep it.
- **A tap on the tab in front** goes back to its first page; there already, to the start of its list.
- VoiceOver and TalkBack read a tab bar: each tab's name, whether it is chosen, and what its dot means.

## The Account sheet

The avatar at the top left of every tab's first page opens it: **Settings**, **Computers** and **Scan a computer's code** in one group, then who is signed in, the other accounts, and **Sign out** and **Delete account**. Settings (this phone's own) and Computers (each computer's) are pages pushed in the sheet, and so are **State** and **Usage** over Settings, each with the system's Back.

A list's filter menu (**Manage computers**), `codync://computers` and `codync://usage` open Computers and Usage as sheets of their own, over the tab in front, which stays as it was. What a link, an alert, a widget or a shortcut opens on a tab closes these sheets first (`AppStore.show`, `showExtensions`): it would open under them.

## Extensions

The third tab (`square.grid.2x2`) holds what a computer has beside its bots: four cards in two columns, **Workflows**, **Browser**, **Network** and **Marketplace**, each pushing its page over them. Its bar is the Bots tab's, with the account button at the leading end. Code: `ExtensionsTab.swift` on iPhone, `ExtensionsTab.kt` on Android; the pages keep their own files.

A card is the agent bubble's ground with corner `xl`, at least 132 high: the name (body, semibold), one line under it and its symbol at the bottom left. The symbols are the text's ink, not a color each: a color there would only decorate, and amber has to stand out. In a window wide enough for a sidebar the four stand in one row; at the accessibility text sizes they are one column, so no name is cut.

The line says what would make somebody open the card, never what the card is for (`ExtensionLine`, the same type with the same tests in both apps):

| Card | Its line |
| --- | --- |
| Workflows | *2 need you* while runs wait for an approval, else how many workflows there are, else *No workflows yet* |
| Browser | *1 needs you* while a page does, else *2 open*, else *No open browsers*, counted over every connected computer |
| Network | *2 of 3 online*, a computer in two networks counted once, else *No network yet* |
| Marketplace | *12 installed*, its connectors and skills, else *Nothing installed* |

*Needs you* is amber, with the [dot](../notification-dots.md) at the card's top right. A computer that can't be reached says why on the three cards about it. Until it has answered once, a card whose number would be none says nothing: *Nothing installed* must be true when it is read.

**One computer for three cards.** Workflows, Network and Marketplace are one computer's. Its badge at the top right (`ComputerPicker`, a menu of every computer with what is wrong beside one that can't be reached) picks it for all three, on the cards and on those pages, and the line under the title names it. With one computer there is no badge, and the cards' title stands alone. It starts on the computer used last, as Usage does. Browser has no badge: it lists every computer's, each in a card of its own, because a page that needs the user can be on any of them.

**Search** is a box on glass (`SearchBox`) where a chat has its message box: 48 high, its end 80 from the bottom of the screen, 8 over the keyboard. Words in it put results in place of the cards, for the picked computer: **Workflows**, **Agents**, **Skills**, then **Connectors**, last because the registry is asked only once typing pauses for 0.3 s and answers late. A row opens what its own list opens. Its × empties the box and puts the keyboard away. `extensions_searched` says what was opened from it, or that nothing was ([events](../../reference/analytics-events.md)).

**Links** land on the page with the cards under it, so Back always leads to them: a pinned workflow (and on iPhone `codync://workflows`; Android has no such link) on Workflows (and that workflow, at the run or step they name), a workflow's notification on its run, `codync://plugins` on Marketplace. An account that is left takes the pages and the picked computer with it.

**Workflows** adds Search to its bar (a title that holds the words, or an id that starts with them; **No results** when none do) and has no New: phones look and answer. Touch and hold pins one on the bot list. **Marketplace** opens with a card of what this computer has: **Connectors & skills** and **Credentials**. **Network** is there for every computer, also without a network, and says so.
