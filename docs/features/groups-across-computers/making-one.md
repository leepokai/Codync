---
description: Read when changing which computer a new group is made on, which bots can be picked together for one, or how an app names another computer's bot to the computer that gets the group.
---
# Making a group across computers

A detail page of [groups across computers](../groups-across-computers.md). How the form looks on each client is in [New bot and New group chat](../../design/ui-conventions/new-bot-and-group.md).

A new group is made on a computer one of its bots is on. The form lists the bots of every computer from the start, each under its computer's name, and a **Computer** row (on the desktop the picker beside Create) says where the group goes:

- **Which ones it offers:** the computers of the picked bots that can have all of them.
- **Which one it starts on:** the first picked bot's, and stays there as more are picked. Where that one is offline or can't have them all, the next that can. The user's own choice holds until the last bot of that computer is unpicked.
- **Who can be picked:** a bot that fits on one of those computers together with the ones picked already. The others are dimmed, and the reason stands under the rows. With nothing picked, everyone fits.
- **Offline is no misfit.** An offline computer's bots can be picked, but no group is made there, so the menu marks it "(offline)". The same holds for a computer the app doesn't reach itself and knows only from another one's network.
- **What comes to light late unpicks nothing.** When a computer comes back and turns out not to know the other one, Create goes off, and the reason stands under the Computer row.

The rule is the apps' and not a host's, since only an app knows every computer it reaches. The three apps each have it (`GroupHome`) and run it on the same cases: [group-home.json](../../reference/fixtures/group-home.json).

## Which computers can share a group

Whether two computers can share a group is asked of both: each one's network view lists the other with `own`, which each checks again itself when a bot is asked in. In several networks, both have to list each other so in the same one: a group's calls go over one network from either side, the one in the bot's address. What `groupBots` lists says nothing about it, as it leaves out the bots of computers it hasn't heard from since it started.

A computer the app doesn't reach itself is known from every one that lists it, with or without bots, and can share a group with any of these. No host is told of another one's new bot: it hears of it as it asks (`groupBots`) or as the two connect again. So the form has each that knows such a computer asked as it opens, and its bots come from the first of them that named any: of those there now, or else of those that are away, whose word can be old. They stay, and stay picked, when that one goes or gives no answer: another may know them too, and the group can still be made there.

## Which bot is which

A computer's own row in its network view also says which of its bots each address is (`agents[].bot`), so two bots of one name are never mixed up. The apps keep that row with their saved list of bots, for while the computer is away. To the computer that gets the group, the app writes another computer's bot as `reviewer@desk.home`, with the network; the host keeps the short form where that is enough.
