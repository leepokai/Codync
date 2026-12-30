---
description: Read when a file in a group with bots of several computers doesn't reach a bot or an app, or before changing how such files are kept, fetched or limited.
---

# Files in a group across computers

How files travel is in [groups across computers](groups.md#files-and-pictures); this page says where they are kept and what they are limited to. The desktop app and the terminal UI know such a group; the phones don't yet ([part 8](groups.md#the-parts)). The code is `host/src/chat/group/across/files.rs` (handing out and fetching), `turns.rs` (before a turn), `posting.rs` (the owner) and `writing.rs` (the member's computer).

## Where they are

| File | Kept |
| --- | --- |
| The user's, in the group | In the group's uploads on the owner |
| The user's, written on a member's computer | In the group's row there until the owner has the message, then only on the owner, under a new id |
| The user's, for a turn of a bot elsewhere | In a folder of the group inside that bot's own uploads, until the bot is out of the group |
| Shared by a bot elsewhere | With that bot, and a copy with the group on the owner (`~/.codync/bots/<group>/files`) |

An app on a member's computer opens a file with the same `readFile` and `readUpload` as any other. Its host asks the owner for each piece and keeps none of it.

A file or a voice note that is all a turn had to say is in the group once: the member's computer tells the owner what of the answer isn't there yet (`unsaid`).

## Limits

- **A turn brings the user's files only.** A file another bot shared is there by the words of its message, so the bot can't read it.
- **A turn brings at most 50 files and 100 MB together**, the newest first. The bot is told the name of each that wasn't brought.
- **A message from a member's computer brings at most 50 files of up to 100 MB each.** There is no lower limit for all of them together.
- **The owner has 20 minutes to fetch a message's files.** After that the message waits and is sent again once the owner next answers. While it is on its way it can't be deleted or edited, and what is written there after it waits behind it.
- **A computer fetches one file at a time** for all such groups, so a large one holds up the turns and messages whose files come after it. What an app opens doesn't wait for it.
- **Without the owner no file of the group opens** on a member's computer, except in a message that still waits there.
- **A Stop while a turn's files come** keeps the turn from beginning, but the files still come.
- **An artifact's card shows as its text** on a member's computer: its page opens on the owner.
- **A voice call with the group works only on the owner.**
