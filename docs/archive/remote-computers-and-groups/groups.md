---
description: Read when you ask what the first plan for groups across computers was, where else a group's messages could have been kept, or what changed between that plan and what was built.
---

# Groups across computers: the first plan

Part of the plan for [work on other computers, and groups across computers](../remote-computers-and-groups.md). How such a group works today is on [groups across computers](../../features/groups-across-computers.md).

## Where the messages could have been kept

Weighed on 2026-12-19:

| Option | The members' computers keep | While the owner is away | Cost |
| --- | --- | --- | --- |
| **One copy on the owner** (chosen) | Their bot's session only | The group can't be read there | Needs calls between hosts; nothing to keep the same |
| Full copies on the members | Every message | Readable, and nobody answers | Every message sent to every computer, and copies to repair after a gap |
| A cache to read on the members | What their apps last read, marked as a cache | The cache, "as of …" | A smaller copy that still has to be kept the same |

## What the first plan said

- A bot of another computer is in `remoteMembers`, beside `members`, by its address (`reviewer@desk`). So it was built.
- Its computer is asked once for each group, and builds the prompt of its turn itself, so the bot's own chat never travels. So it was built.
- The owner sends the newest 24 messages at most, a bot's cut at 2,000 and 64 KiB in all, the oldest dropped first. So it was built, but only a bot's messages from before the round are cut.
- A bot whose computer is away at its turn is passed over with a line in the group. So it was built.

The rest changed on the way:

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
