---
description: Read when changing the New bot or New group chat form on any client, or the page a group is edited on, which New group chat shares its parts with.
---
# New bot and New group chat

Both open from the + menu on every client, as one short sheet. What they don't ask starts on the defaults and changes afterwards, in the bot's Settings or the group editor. The name may stay empty: the host names an unnamed bot after its first conversations, and a group is then called after its bots, as its empty field shows. With more than one computer, New bot also picks the one that gets the bot, and a new group goes to [one of its bots' computers](#the-computer-a-group-is-made-on). The desktop puts Cancel and Create in a footer, the phones put Create in the sheet's header.

| | New bot | New group chat |
|---|---|---|
| Phones | Its avatar, the centered name, then the shapes and colors as wrapping centered grids, the picked one ringed | [The group's own page](#a-new-group) |
| Desktop | The same (`NewBotView.tsx`) | [The group's own page](#a-new-group) |
| Terminal (`view/forms.rs`) | The bot settings form | The form a group is edited in, without what the group works on |

## A new group

It looks like the page the group is changed on later, in the same parts, which have one name on every client: `GroupPage`, `GroupNameField`, `MembersSection`, `CandidatesHeading` and `MemberRow` (iPhone `GroupPage.swift` and `GroupsAcrossViews.swift`; Android `GroupEditor.kt` and `GroupsAcrossViews.kt`; desktop `GroupPage.tsx`). From the top: the picked bots' faces, the name, and **Members**.

- **A row per bot**, in the list's order, under their computer's name where there is more than one computer: the face, the name, and at the end a circle that is ticked once the bot is picked. The whole row is the button. A name that is longer than its line wraps, a computer's too, here and on the group's page: two that begin alike differ in what would be cut.
- **No row moves while bots are picked.** The name made of them stays on one line in the empty field. What there is to say of the ones picked (a bot on another computer takes part once it is allowed there) stands under the rows, over how the group answers. Nor does one move when a computer falls asleep: its name keeps the room of the line that says so (`CandidatesHeading`'s `note`). Only in a large text on the phones (the iPhone's accessibility sizes, 1.5 times on Android) it doesn't, as a quarter of the screen would stand empty: the line makes its room as it comes.
- **Why it couldn't be created** stands under the title, in sight however many bots there are.

What differs is the keyboard and the button:

| | Phones | Desktop |
|---|---|---|
| Opening | The keyboard stays down: the bots are what matters, the name may stay empty, and the keyboard would cover the rows. New bot opens with it up, as its name is the one thing typed there. | The cursor is in the name |
| Return | Ends the typing, as in the editor, so a name can be typed first and the bots picked after it | Creates the group |
| Creating | The checkmark in the header | Create in the footer, beside Cancel and the computer |

### The computer a group is made on

Only with more than one computer, and then always there, between the name and Members (on the desktop in the footer, beside Create), so that no row moves as the first bot is picked. [Which computer it can be](../../features/groups-across-computers/making-one.md).

| Picked | The row | Under it (on the desktop over the footer) |
|---|---|---|
| Nothing | "Pick a bot first", in the faint color; it doesn't open | Empty, its room kept |
| Bots of one computer | That computer, with nothing to choose | "The group works only while Mac mini is on and awake." |
| Bots of several | A menu of theirs, offline ones marked and not to be picked | The same, for the chosen one |
| Bots no computer can have now | That computer; where there is none, "None" on the phones and nothing on the desktop | Why, and what to do about it |

The row and the line under it are as tall as the longest thing each can say (hidden copies of all of it are laid out with them), so neither a name on two lines nor a reason that comes late moves anything. In a desktop window under 637 px high both take only the lines they need: the form is as tall as it gets there whatever they say, and the bots' rows need the room. On the phones only the menu says "(offline)": of the computer in the row, the line under it does. A bot that can't join the picked ones is dimmed but still a button: pressing it brings the reason under the rows into sight, and a screen reader says the reason with the row.

### The desktop's sheet

On the desktop the editor is a sheet of one size. A new group's is never smaller, and grows with its bots as far as the window goes, so they are in sight without scrolling. Its top stays where it opened (`growsTo` of `Sheet`, `Overlay.tsx`): another computer's bots that come later, or a line more under the rows, make it grow down. They are asked for as the + menu opens, so they are mostly there before the sheet is.
