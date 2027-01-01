---
description: Read when changing the New bot or New group chat form on any client, or what it shares with a group's page on the phones.
---
# New bot and New group chat

Both open from the + menu on every client, as one short sheet. What they don't ask starts on the defaults and changes afterwards, in the bot's Settings or the group editor. The name may stay empty: the host names an unnamed bot after its first conversations, and a group is then called after its bots, as its empty field shows. With more than one computer, the sheet also picks which one. The desktop puts Cancel and Create in a footer, the phones put Create in the sheet's header.

| | New bot | New group chat |
|---|---|---|
| Phones | Its avatar, the centered name, then the shapes and colors as wrapping centered grids, the picked one ringed | [The group's own page](#a-new-group-on-the-phones) |
| Desktop (`NewBotView.tsx`) | The same | In the same layout: the picked bots' faces, the centered name, then the bots as a wrapping centered grid, each a face with its name under it, ringed when picked. The name wraps and is never cut |
| Terminal (`view/forms.rs`) | The bot settings form | The form a group is edited in, without what the group works on |

## A new group on the phones

It looks like the page the group is changed on later, in the same parts: `GroupPage`, `GroupNameField` and `MembersSection` (iPhone `GroupPage.swift`; Android `GroupsAcrossViews.kt`, `GroupEditor.kt`). From the top: the picked bots' faces, the name, and **Members**.

- **A row per bot**, in the list's order, then those of other computers under each computer's name: the face, the name on one line, and at the end a circle that is ticked once the bot is picked. The whole row is the button.
- **No row moves while bots are picked.** The name made of them stays on one line in the empty field. What there is to say of the ones picked (a bot on another computer takes part once it is allowed there) stands under the rows, over how the group answers.
- **It opens with the keyboard down.** The bots are what matters, the name may stay empty, and the keyboard would cover the rows. New bot opens with the keyboard up: its name is the one thing typed there.
- **Return ends the typing**, as in the editor. Only the checkmark in the header creates the group, so a name can be typed first and the bots picked after it.
- **Why it couldn't be created** stands under the title, as in the editor why it couldn't be saved: in sight however far down the page is.
