---
description: Read when changing a group that has bots of another computer, for who owns it, how a member's turn travels, where the transcript is, and what waits while a computer is away.
---

# Groups across computers

A group can have bots of several of the user's computers. One computer has the group; the others take part and read it from there. How a group answers is in [groups and replies](groups-and-replies.md) and [rounds](conversations/rounds.md); this page is what more than one computer adds. Users read about it in the [manual](../../web/content/docs/groups.mdx). It was built from part B of [other computers](../archive/remote-computers-and-groups.md), whose [decisions](../archive/remote-computers-and-groups.md#decided) it follows.

## Contents

- [What is decided](#what-is-decided)
- [Words](#words)
- [How it works](#how-it-works)
- [Safety](#safety)
- [Away, restarts, limits](#away-restarts-limits)
- [In the apps](#in-the-apps)
- [Analytics](#analytics)
- [Where the code is](#where-the-code-is)

## What is decided

1. Bots of several computers can be in one group. The computer it was made on **owns** it: it keeps the transcript and runs whose turn it is. Any computer can make one; none is the master.
2. Only the user's **own** computers: in the same Codync account and the same codync-network. Computers in no account are left out (decision 11), and other people's computers are not planned.
3. **One copy** of the transcript, on the owner (decision 12). The other computers read it through the owner and store none of it, so there the group can't be read while the owner is away.
4. The members' computers can write there: the user in their apps, and their bots. While the owner is away, what was written waits on that computer, where the user can delete it.
5. A computer is asked once per group and bot before its bot takes part.
6. Permission cards stay on the computer where the agent runs. The owner's group says who waits for one, and where.
7. A group's turns don't count against the limit on letters between two bots. They count against the group's own limits and against 60 turns an hour for each group on the member's computer (decision 8).

## Words

| Word | Means |
| --- | --- |
| Owner | The computer the group was made on |
| Member's computer | One whose bot is in a group another computer owns |
| Remote member | That bot, as the owner sees it: `reviewer@desk` |
| Its row | The group in the lists of the member's computer: a name, the owner, how the group stands while the owner can be read, and what waits to be sent; no messages are kept in it |

## How it works

All of it goes over calls ([why](../archive/remote-computers-and-groups/tools-and-calls.md#a2-transport-a-call-on-codync-network)), not letters: a call is answered or fails at once, so nothing waits in an outbox behind the user's back, and the letters' limits stay as they are for bots that write to each other.

### Which computers are the user's own

A host tells the cloud the public keys it has in its networks (`POST /v1/host/network-keys`), and its state (`GET /v1/host/state`) lists the keys of the account's other computers. A computer is the user's own when the key its connection proved is on that list. Both sides check it at every call. The list is kept, so it holds with the cloud unreachable, and goes with the account.

### Making one

A new group is made on a computer one of its bots is on. The form lists the bots of every computer from the start, each under its computer's name, and a **Computer** row (on the desktop the picker beside Create) says where the group goes:

- **Which ones it offers:** the computers of the picked bots that can have all of them.
- **Which one it starts on:** the first picked bot's, and stays there as more are picked. Where that one is offline or can't have them all, the next that can. The user's own choice holds until the last bot of that computer is unpicked.
- **Who can be picked:** a bot that fits on one of those computers together with the ones picked already. The others are dimmed, and the reason stands under the rows. With nothing picked, everyone fits.
- **Offline is no misfit.** An offline computer's bots can be picked, but no group is made there, so the menu marks it "(offline)". The same holds for a computer the app doesn't reach itself and knows only from another one's network.
- **What comes to light late unpicks nothing.** When a computer comes back and turns out not to know the other one, Create goes off, and the reason stands under the Computer row.

Whether two computers can share a group is asked of both: each one's network view lists the other with `own`, which each checks again itself when a bot is asked in. In several networks, both have to list each other so in the same one: a group's calls go over one network from either side, the one in the bot's address. What `groupBots` lists says nothing about it, as it leaves out the bots of computers it hasn't heard from since it started. The rule is the apps' and not a host's, since only an app knows every computer it reaches. The three apps each have it (`GroupHome`) and run it on the same cases: [group-home.json](../reference/fixtures/group-home.json).

A computer's own row in its network view also says which of its bots each address is (`agents[].bot`), so two bots of one name are never mixed up. The apps keep that row with their saved list of bots, for while the computer is away. To the computer that gets the group, the app writes another computer's bot as `reviewer@desk.home`, with the network; the host keeps the short form where that is enough.

### Joining

A new member is named by its address, in a new group (`createBot`) or an existing one (`updateBot`), and the owner looks it up in what the other computers told it. Computers tell each other their bots only when one asks another, but an app that reaches a computer knows a bot just made or renamed there at once. So before the owner refuses a bot it never heard of, it asks all the others and waits up to 5 seconds for their answers, the whole 5 while one of them is away. Any other refusal comes at once: a computer the owner doesn't know (one that joins a network tells the others itself), or a bot it did hear of on one that isn't the user's own. A bot the group has already isn't looked up again.

The owner asks the member's computer (`group_join`), which puts an Allow card in the chat of the bot that is asked. The owner shows "waiting for desk" and gives that member no turn until then. Allowed, the member's computer keeps that (group, owner's key, bot) and makes the group's row. The owner asks again every 5 seconds for 10 minutes, then each minute, also after a restart, and the group says when the bot takes part. The question it asks again goes without `ask`, so it puts up no second card. Declining, or no answer within a day, takes the member out again, which the group says too. The answers carry the bot's id there, its name and what it is for, so a bot that was renamed stays the same member. The level the bot works at there isn't a setting of its own: it is what that computer's access rules already give the owner's computer, read again at every turn.

### A member's turn

1. The owner's round gives a remote member its turn like any other side: tagged, next in line, or asked by another member. Several answer at once, and the last one tagged sums up.
2. Instead of a fork here, the owner calls `group_turn` with **data, not a prompt**: the group's name, who takes part, up to 24 of the newest messages with what they quote (a bot's from before this round cut at 2,000 bytes, 64 KiB in all, the oldest dropped first), which of them it is to answer (always among them, however much was said since), whether others answer at the same time, and the level the round is held to.
3. The member's computer checks the caller and the permission, builds the prompt itself, and asks its bot on a page of its own between that bot and the group, as it does for a question from another computer. So work handed out, further questions, cards and restarts behave as they do there. Its own chat never leaves the computer: only the answer does.
4. The owner waits with `group_wait`, which answers as soon as there is news: working and on what, waiting for an approval, or the end. The answer goes into the transcript as the member's. A Stop in the group goes there too (`group_stop`).
5. When the answer is "under way" (the bot handed out work), the owner ends that turn with what was said so far. The result comes later as a message of the bot's ([writing](#writing-from-a-members-computer)).

While such a bot is in a group, the owner's own bots there work at the level this computer's access rules give the other computer (Auto unless a rule says else), as they do when that bot writes to them directly: they read its words.

Each turn starts from the newest messages, as a local member's first turn in a round does. For older ones the bot has `search_history` with the group's address, which reads them from the owner.

### Reading on a member's computer

The member's host keeps one call open to the owner for each group (`group_follow`): it answers with the messages that changed since a revision, and with the group's state. The host passes them to its apps as events of the group's row, keeps the newest 200 in memory for an app that comes back, and drops them once the owner is away. `history` for that row, and a bot's `search_history` there, are calls too (`group_history`). While the owner is away or refuses, `history` answers with what waits for it here and what it refused, so an app opened anew shows those too. Nothing is written to the database, and the apps keep these messages, and the last one its row shows, out of their own saved copy.

Only what a chat shows travels: a message's words, the ids and names of its files, who said it, what it quotes, its reactions and the level it is held to. Cards that wait on the user, `/side` questions, file paths and links into chats stay on the owner. So does what a bot there does or asks, which names files and commands: the row says only who works, and who waits for an approval and where. The bots go by the names the member's computer knows: its own by itself, the others by their address. Between the owner's messages that computer shows a line for each turn its own bot took, right after what it answered, which opens that bot's work. Reading the group marks it read on the owner (`group_seen`), where that is kept.

### Writing from a member's computer

What the user writes in an app there, or a bot of that computer from its own chat (`send_message` to the group), goes to the owner at once (`group_post`). The owner puts it in the group as the user's ("from desk") or the bot's, and the round goes on as for a message written there. Where the owner is away, or something waits already, the message waits in the group's row on that computer (`waitsFor`), also over a restart, and goes in order once the owner answers. Until then the user can delete it or take it back into their message box. Each message has an id, so one whose answer got lost adds nothing twice. One the owner refuses says why.

Such a message is held to what the owner's access rules let that computer do. It runs no `/` command of the owner's and answers no choice card that waits there, which that computer doesn't show either. A reaction and a Stop go to the owner too (`group_act`), and only while it answers. Deleting the group's row, or the bot, tells the owner, which takes the bot out.

The result of work a member handed out, and an answer the owner stopped waiting for, come the same way, as messages of the bot's. A turn for another computer hands out work only where the member's rule for the owner is Allow, as everywhere.

### Files and pictures

A file stays where it was sent or shared, and its message names it by an id and a name, never a path. Whoever needs it asks for it in pieces (`group_file`): an app on a member's computer through its host as the user opens it, the owner when a message with files comes from a member's computer, and a member's computer before a turn whose messages have files from the user, up to 100 MB. The bot reads those in its own uploads folder, where they stay until it is out of the group; one that couldn't be fetched is named to it as missing.

A file a bot shares with `send_file` in its turn goes to the group as a message of its own, before its answer. A computer hands out only what a message in the group names that the other one reads, or what waits there to be sent. The owner fetches nothing for a message it refuses. [Where files are kept, and their limits](group-files.md).

## Safety

- The caller is the computer whose key the connection proved, never a name it writes. Every call checks that it is the user's own, and that the group has a bot there: on the member's computer one that was allowed, on the owner also one whose Allow it hasn't heard of yet.
- The member's computer builds the prompt and marks the group's words as a conversation it was given. What the owner sends is data.
- A turn runs at the stricter of the member's computer's rule for the owner and the level the owner's round is held to. The answer carries that level back.
- An owner that is a cloud computer, or a member on one, is said to be one where it is allowed: its provider can read what is said there.
- A bot that writes from a member's computer can write only into a group it was allowed into, and only as itself.
- Taking out the member, deleting the group on either side, or either computer leaving the account or the network ends it: the row goes, the permission with it, and what runs is stopped. The owner takes the member out and the group says so; back again, it is asked for anew.

## Away, restarts, limits

| When | What happens |
| --- | --- |
| The owner is away | No turn runs. On the members' computers the group can't be read and says so; what is written waits, and goes first once the owner is back |
| A member's computer is away at its turn | It is passed over, with a line "Reviewer got no turn: desk is away.". Its next turn shows the newest messages anyway |
| It goes away during its turn | The owner asks again for 2 minutes, then the turn failed and the group says so. If it answers later, that comes as a late message |
| A turn takes over 10 minutes | The next side speaks meanwhile, as for a local member |
| Either host restarts | The turn has an id made of its round and message: the owner asks for it again, and the member's computer goes on with it or says how it ended. One whose files were still coming starts over |
| Over 60 turns an hour for the group | That computer refuses, and the group says so |
| An older Codync on the other computer | Its bot is taken out again, and the group says why: Codync there is too old, or has to be updated |

### Known limits

- **Rules for one bot don't count.** A group is no bot of the owner's computer, so only a rule for all of that computer's agents, or for every computer, sets the level of its turns; with none, the network's default does.
- **With *Reach from anywhere* off on either computer**, or a relay of its own in use, the bots of other computers stay in the group but get no turn, and the group says why at each. Rows and waiting cards stay too; all of it works again once the switch is on. An Allow pressed meanwhile lets nothing in.
- **After the switch is on again on the group's computer, or Codync was updated there**, new messages can take 5 minutes to come on the others. Older pages and a bot's search ask it at once.
- **The 60 turns an hour are counted in memory**: a restart of the member's host starts the count again. A turn counts before it starts, so one that then fails to start uses one up.
- **A bot just made on another computer may be missing** from the group editor and a new group's form: they list what the owner heard last (`groupBots`), asked again behind them at most once a minute. No app puts a missing one in a group yet, though the owner [would find it](#joining).
- **A restart of the owner's host forgets the others' bots.** Those of a computer that is away are in no form until it is back, and no group takes one in meanwhile.
- **A bot renamed on its computer keeps its old name in the group** until its computer is asked again: when the group is renamed, or a turn is refused.
- **Once a bot is taken out, the access rule for its computer no longer holds the owner's bots that read what it said.** Its messages keep the level its computer gave them.
- **A bot that was declined, then allowed, then taken out reads as declined** while that first card is kept. Asking again puts up a new card either way.
- **A group can be left with nobody**: it may have bots of other computers alone, and the last one can be declined or its computer leave.
- **A Stop in the moment a turn is on its way out** may not reach the other computer. The bot there works on, and its answer isn't written.
- **An export of the bots leaves them out**: the group's file names only the bots here, and a group with none here isn't in it.
- **A computer that quits counts as online for up to a minute**: its open connection has to time out, then two tries to reach it fail (44 or 54 seconds in all, measured 2026-12-31). The group editor asks for the bots once, as it opens, and so does a new group's form for a computer the app doesn't reach itself: one opened before that doesn't say "Asked once desk is back", and doesn't correct itself.
- **A message waits after 5 seconds without an answer.** Where the owner refused to be read, it can wait 5 minutes more once that is over. One with files always waits a moment, as the owner fetches them.
- **A reaction and a Stop are never kept for later**: while the owner is away they fail, which can take 30 seconds to show. The owner takes them from a computer that has a bot in the group, whatever its access rules say.
- **A group or bot deleted while the owner is away isn't told again.** The owner learns it when that computer refuses the bot's next turn.
- **From its own chat a bot only posts in such a group**: naming a member beside the group's address is refused. A message there is at most 100,000 bytes long.
- **Not checked on a physical phone: the face of a bot on another computer in a notification.** A host test covers what the alert carries (`faces` in `host/src/remote/push.rs`).

## In the apps

The same on the desktop, iPhone, Android and in the terminal UI:

- The group editor lists the bots of the user's other computers (`groupBots`) with their computer's name, where the host offers them (`hello.groupsAcross`; an older one offers none). One that has to be allowed yet, or whose computer is away, says so on its row.
- On a member's computer the group stands in the list with "on laptop" beside its name. Its name and members are changed on the owner.
- While the owner is away the chat shows that instead of the messages, and what waits to be sent, each with Remove and the user's own with Edit.
- An app that reaches the owner too shows the group once, as the owner has it (`ownedBy.group` is its id there), unless the list leaves the owner out.
- A bot of another computer has the avatar it has there, which its computer tells once it is asked. Until then, in the form too, it has one picked by its address.
- The terminal UI has no rule for [where a new group is made](#making-one): it is attached to one computer, which gets the group.

## Analytics

On the owner: `group_remote_member` (`added`, `allowed`, `declined`, `failed`, `removed`, `unknown`) and `group_remote_turn` (`answered`, `passed`, `failed`, `away`, `limited`, `refused`, `stopped`, `late`). On the member's computer: `group_remote_turn_served`, `group_remote_post` (`from`: `user`, `bot`; `outcome`: `delivered`, `queued`, `deleted`, `refused`) and `group_remote_read` (`ok`, `owner_away`, `failed`, each time that changes). Never names or words.

In the app, where there are several computers to choose from: `group_placed`, when a new group was made or couldn't be, and once per form for each thing that stood in the way (`update`, `apart`, `account`, `kept`, `offline`).

## Where the code is

| What | Where |
| --- | --- |
| Which computers are the user's own | `host/src/remote/own_computers.rs`, `cloud/src/routes/network-keys.ts` |
| A member's computer: joining, turns, its prompt, the row | `host/src/chat/group/across/{joining,turns,prompt,reading,writing}.rs` |
| The owner: members, what it tells and takes, files | `host/src/chat/group/across/{members,telling,posting,files}.rs`, `host/src/chat/rounds/away.rs` |
| Which computer a new group is made on | `GroupHome.swift`, `GroupHome.kt`, `group-home.ts`; the form: `NewGroupPlan`, `NewGroupOffer` and the Computer row (`GroupComputerSection`, on the desktop `GroupHomeChoice.tsx`) |
| Desktop | `apps/desktop/src/shared/groups-across.ts` |
| Terminal UI | `host/src/tui/app/groups_across.rs` |
| iPhone | `GroupsAcross.swift` (CodyncKit), `GroupsAcrossViews.swift`, `BotStore+GroupsAcross.swift` |
| Android | `GroupsAcross.kt` (core), `GroupsAcrossViews.kt`, `HeldGroups.kt` |
| Two hosts end to end | `host/tests/network_groups_e2e.rs`, `apps/desktop/e2e/groups-across.spec.ts` (needs `--local-cloud`, so CI skips it) |
