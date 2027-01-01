---
description: Read when changing the phones' More tab, its four cards and what each one's line says, its search, how Workflows, Browser, Network and Extensions pick their computer, or where a link to one of them lands.
---

# The phones' More tab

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

**Search** is a box on glass (`SearchBox`) where a chat has its message box: 48 high, its end 80 from the bottom of the screen, 8 over the keyboard. Words in it put results in place of the cards, for the picked computer: **Workflows**, **Agents**, **Skills**, then **Connectors**, last because the registry is asked only once typing pauses for 0.3 s and answers late. Other words take the connectors found for the last ones away at once. Under the results stands a spinner until the skills and the registry answered, then the registry's next page while there is one; *No results* only once all of it is in. What couldn't be answered says why there, with **Try again**, and is asked again by itself once the computer can be reached; what was found before it stays (`MoreAnswers`). A row opens what its own list opens. Its × empties the box and puts the keyboard away. `more_searched` says what was opened from it, that nothing was, or that something couldn't be answered ([events](../../reference/analytics-events.md)).

**Links** land on the page with the cards under it, so Back always leads to them (a search left open there ends with the link): a pinned workflow (and on iPhone `codync://workflows`; Android has no such link) on Workflows (and that workflow, at the run or step they name), a workflow's notification on its run, `codync://plugins` on the agents, connectors and skills. The same workflow link or notification opened again leads there again, also from a page opened over it. An account that is left takes the pages and the picked computer with it. A chat that is open closes first: [leaving a chat by a link](phone-navigation.md#leaving-a-chat-by-a-link).

**Workflows** adds Search to its bar (a title that holds the words, or an id that starts with them; **No results** when none do) and has no New: a workflow is made and changed on a computer. Touch and hold pins one on the bot list. **Extensions** opens with a card of what this computer has: **Connectors & skills** and **Credentials**. **Network** is there for every computer, also without a network, and says so.

**A card and the page behind it share a name.** So a Maestro flow opens a card by its id, made of its English name (`card-workflows`, `card-browser`, `card-network`, `card-extensions`; `apps/maestro/subflows/extension.yaml` taps it), and one that opens Extensions by its link waits for *Credentials*, which no card says.
