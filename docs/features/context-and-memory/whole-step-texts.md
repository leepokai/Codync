---
description: Read when changing what Codync keeps of a tool call beyond the start its entry shows (long output, long arguments), what is left out of it, or when it is deleted.
---

# A step's whole texts

A step's entry goes to every app, so it keeps the first 6,000 bytes of what the call returned (`STEP_TEXT`) and the
first 400 characters of each argument (`tool_input::kept`). A test's verdict or an error stands at the end of what a
command printed, and the agent's own copy goes when its session is compacted. So the host keeps the whole text
beside the entry, for the agent to look up by the step's number later. No app and no tool reads it yet: that is a later
part of [the plan](../../plans/recap.md).

## What is kept

When a step ends, `Actor::keep_texts` (`agent/bot/step_texts.rs`) writes what its entry had no room for, and
`keep_cut_texts` does for one cut off with its turn or the host:

| Text | Kept when | Not kept |
|---|---|---|
| Output | it is longer than `STEP_TEXT` | a file's change: the file and git have it |
| Arguments | the entry cut one, as [an approval card](../chat-messages/approval-cards.md) shows them (`tool_input::whole`, 64 KB) | an edit's, and a command its step's title has whole |

- At most 100,000 bytes of an output, counted with its secrets hidden. Past that its start and its end, half each, with
  how many bytes are missing between them in the text and in `left_out`.
- Arguments past 64 KB are shortened as on a card: of each, the first 2,000 characters and how many more there were
  (`… +12`). `left_out` stays 0.
- An update after the end (work in the background) replaces the text, and a short one removes it.
- **A restart in the middle of a step.** The agent goes on, and doesn't say again what it told the host before. So the
  arguments are written as they come, and what a step printed so far as the host stops. A crash leaves no time for that:
  the end brings the whole output again (Claude Code's and Codex's always does), but of a step whose agent then says
  only that it ended no more output is kept than its entry has.
- The entry, the history and the sync stay as they were: nothing tells an app that more was kept.

## What is left out

- **What Codync keeps elsewhere.** The result of Codync's own tools (chats, memory, tasks, other bots, routines) and of
  the `remote` tools is a copy. It would outlive what the user deletes there, or the right to read another computer. An
  agent asks again instead. Those that act on something outside Codync are kept: `computer`, `browser`, `composio` and
  a dev server's log. One function decides (`step_texts::copies`), and a server of Codync's it doesn't name isn't kept.
  It goes by the call's label, else by how its agent writes a call (`own_tool::Spelling::server`): `remote`'s tools and
  a new one have no label on an agent with a way of its own.
- **A script that may have called one of those** (OpenCode's Code Mode), read from its code.
- **A workflow's log**, which no agent can look up.
- **Secrets.** A line with a key, a token or a password reads `[withheld]` (`codync_mem::secrets::mask`), a key block
  as one, with what shares its lines. Half a secret is none any rule knows, so around the cut of an output one is looked
  for 16 KB further, and in arguments before they are cut. A password that one end of a long output names is hidden at
  the other too; one named only in what isn't kept isn't known. An argument with a credential's name reads `••••`. Card
  numbers stay: one timestamp in ten passes their checksum, and logs are full of them. A text made of one key header and
  thousands of footers takes far longer to mask than others of its size: each footer is read back to that header.

## Where, and how long

Table `step_texts` in the host's database, readable by this account alone: the entry's `seq`, which text, when, and the
text compressed (`store/step_texts.rs`). It never leaves the computer: not to a phone, another computer, the cloud or
analytics. The table is made with the others (`Store::open`), so the schema version stays.

- **It goes with its entry**, in the same statement (a foreign key): a deleted thread's, a deleted bot's.
- **A rewind deletes it** in the transaction that takes the step back. A result that comes later isn't kept.
- **In a chat that is never deleted** (a bot's, a group's, a page's) it goes as many days after its step was made as a
  thread does after it ended (`threadKeepDays`, 30 by default; 0 keeps it), at host start, once a day and as the choice
  changes ([older threads](../work.md#older-threads)). The entry stays with its start.
- **New session deletes nothing**, as with the messages before it.

A text that couldn't be written is a host error (`couldn't keep a step's whole text`), without its content, and so are
old ones that couldn't be deleted (`couldn't delete old steps' whole texts`).
