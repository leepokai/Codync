---
description: Read when building or changing a group that has bots of another computer, for who owns it, how a member's turn travels, where the transcript is, what waits while a computer is away, and the parts it is built in.
---

# Groups across computers

**Status: approved (decisions of 2026-12-19), being built** as part B of [other computers](../remote-computers-and-groups.md), in the [parts](#the-parts) below, which say what is **Built**; users see nothing of it before the last. Brought up to date on 2026-12-28 with how groups answer since [conversations](../../features/conversations.md): in rounds, several at once, one summing up. The decisions stand; what changed is how they are built ([what changed](#what-changed-since-the-first-plan)).

A group's members are bots of one computer today ([groups and replies](../../features/groups-and-replies.md)). Only the conversation of two bots crosses computers.

## Contents

- [What is decided](#what-is-decided)
- [Words](#words)
- [How it works](#how-it-works)
- [Safety](#safety)
- [Away, restarts, limits](#away-restarts-limits)
- [In the apps](#in-the-apps)
- [Analytics](#analytics)
- [The parts](#the-parts)
- [What changed since the first plan](#what-changed-since-the-first-plan)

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

All of it goes over calls ([A.2](../remote-computers-and-groups.md#a2-transport-a-call-on-codync-network)), not letters: a call is answered or fails at once, so nothing waits in an outbox behind the user's back, and the letters' limits stay as they are for bots that write to each other.

### Which computers are the user's own

A host tells the cloud the public keys it has in its networks (`POST /v1/host/network-keys`), and its state (`GET /v1/host/state`) lists the keys of the account's other computers. A computer is the user's own when the key its connection proved is on that list. Both sides check it at every call. The list is kept, so it holds with the cloud unreachable, and goes with the account.

### Joining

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

## In the apps

The same on the desktop, iPhone, Android and in the terminal UI:

- The group editor lists the bots of the user's other computers (`groupBots`) with their computer's name, where the host offers them (`hello.groupsAcross`; until part 9 only one started with `CODYNC_GROUPS_ACROSS=1`). One that has to be allowed yet, or whose computer is away, says so on its row.
- On a member's computer the group stands in the list with "on laptop" beside its name. Its name and members are changed on the owner.
- While the owner is away the chat shows that instead of the messages, and what waits to be sent, each with Remove and the user's own with Edit.
- An app that reaches the owner too shows the group once, as the owner has it (`ownedBy.group` is its id there), unless the list leaves the owner out.
- A bot of another computer has the avatar it has there, which its computer tells once it is asked. Until then, in the form too, it has one picked by its address.

## Analytics

On the owner: `group_remote_member` (`added`, `allowed`, `declined`, `failed`, `removed`) and `group_remote_turn` (`answered`, `passed`, `failed`, `away`, `limited`, `refused`, `stopped`, `late`). On the member's computer: `group_remote_turn_served`, `group_remote_post` (`from`: `user`, `bot`; `outcome`: `delivered`, `queued`, `deleted`, `refused`) and `group_remote_read` (`ok`, `owner_away`, `failed`, each time that changes). Never names or words.

## The parts

Each is a pull request of at most 1,500 lines of code that works alone. Nothing is offered to users before the last one: the host lists no other computer's bots for groups until then.

1. **Own computers** (**Built**): the cloud and the host know which computers of a network are in the account ([network keys](../../reference/remote-relay/network-keys.md), with its [limits](../../reference/remote-relay/network-keys.md#limits)). `networkStatus` says it as `own`.
2. **The member's computer** (**Built**): joining with its Allow card, the group's row, turns and their limit.
3. **The owner** (**Built**): remote members in the rounds, waiting for them, away and restarts.
4. **Reading** on a member's computer (**Built**), through the owner.
5. **Writing** from a member's computer (**Built**), with its queue.
6. **Files and pictures** in such a group (**Built**), both ways.
7. **Desktop and terminal UI** (**Built**).
8. **iPhone and Android** (**Built**).
9. **Turned on**: site, manual, dashboards, the walk on two hosts, and this page moved to `docs/features/`.

What each part leaves open, and where its code is: [limits](group-limits.md), and those of [files](group-files.md#limits).

## What changed since the first plan

| First plan | Now | Why |
| --- | --- | --- |
| The owner's `run` and `speakers` give turns one after another | The [rounds](../../features/conversations/rounds.md) do | They were rewritten |
| A turn is a letter (`meta.group`) | A call, then waiting for it | Letters wait a day for a computer that is away; a turn must not |
| The member's tags give others a turn | It asks them with `send_message` | No bot's tag does any more |
| A session per group that goes on | A fresh one each round | So do local members' |
| A restart ends the turn in flight | It goes on | Rounds go on after a restart now |
| The permission is a rule with its own level | The permission alone; the level is the access rule's | One place to set a level |
| The card is in the lead bot's chat | In the chat of the bot that is asked | It is that bot that will work |
