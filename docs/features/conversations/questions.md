---
description: Read when an answer between two bots or threads is late, lost or told twice, or a fork reads too much or too little.
---
# Questions, and what a fork reads

## Questions

A question waits until its recipient answers, passes or can't, however many turns, further questions or tasks that
takes. It ends once, and whoever asked hears it once: a thread or somebody outside where they asked, a bot through a
fork, on the page it asked from or, for a chat, on the question's own. No answer goes into a chat by itself
([records](records.md)).

| It ends | When |
| --- | --- |
| `answered` | Its recipient's turn is over and nothing started for it is left: what was said last is the answer. A `send_message` that names it in `replyTo` answers it at once |
| `passed` | The same, with nothing said |
| `failed` | With a reason: `stopped` (the user did, or deleted either side), `error`, `notStarted`, `restart` (cut off twice), `gone` (deleted by the time a host starts), `closed` (the user closed that way), `over` (the asked thread's task ended; whoever has it work, its bot or the outside party that started it, is answered all the same), `expired`, `refused`, `limited` (the user's limit on the group's replies was reached first), and `lost`, which no path should leave |

**A question asked for a question.** When the turn that answers asks somebody else, that question is for the first one,
and the first waits for it. The fork that asked gets one turn once nobody it asked has a turn left, however many that
were: each has answered, failed, or only waits for the work below. So a circle resolves:

```text
Ada asks Bo ─▶ Bo asks Cy ─▶ Cy asks Ada ─▶ Ada asks Bo again
     the last one joins Ada and Bo's open round, and Bo's fork, idle while it waits, answers it;
     then Ada answers Cy, Cy answers Bo, and Bo answers the first
```

**Longer work.** When all that is left is work the user can see (a task, its report on the way, a follow-up), nobody has
a turn left. The question stays `waiting`, a fork that asked gets one turn with what was said so far ("under way"), and
the round settles. What comes back opens a round, the fork that handed it out answers there, and that answer goes to
whoever asked. A report its fork has nothing to add to, or couldn't read, answers with its own words, and each answers
the question it was made for, whatever its thread goes on with since.

- A computer that is away, or hasn't answered within a day, and a coding agent's session, which reads its mail by
  itself, are the same: no turn left. A letter no computer took within a day ends its question as `expired`; one that was
  taken, or a session's, after a week without an answer.
- A thread, an outside party and another computer hear only the final answer. Several a chat asked in one
  message its fork reads together, once all have ended; those asked in separate messages, as each comes.
- A thread asks its own bot as it asks any other (`bot:<id>`), on the page of the two, and waits for the answer the same
  way, also while it depends on other work.
- What a fork says with `send_message` to whoever asked, without naming the question, while something it started still
  runs, counts as said so far.

**Nothing waits for itself.** A question isn't kept waiting for work that can't end before it is answered: the task of the
thread that asked, or one that follows it (`update::keeps_waiting`). An update of that task is the answer by itself: the
thread gets the change alone, and what the fork says besides stays on the page. A thread that only waits for an answer
gives up its place among the bot's threads at once, so the work the answer needs can start with a single place. Once
the answer is there and no place is free, its task is first in line ([the dispatcher](../work.md#the-dispatcher)).

**What an agent leaves running by itself** (a background command, a subagent) is part of the turn that left it. The
question waits and the round stays open, while the other side may speak. When the agent begins a turn of its own about
it, that turn is for that question; when it says nothing, it is asked once what came of it. A server left listening
isn't such work, and a turn begun over it once the round is over is stopped: nobody waits for what it says.

## What a fork reads

A fork is a copy of its home, instructions, tools and history to the byte
([append-only](../../architecture/prompt-format.md#append-only)). Everything about the round comes after, from
`chat/rounds/opening.rs`:

- **Entering a round, all of it once**: what the page is, who takes part and their addresses, how to talk there, the
  records of the last five rounds, the newest 24 messages with how many came before them, and what the turn is for.
- **Each later turn, only what is new.**
- **After its session was summarized or lost, all of it again**, from what is true then. The same for a turn on the
  user's words when something was left out only for where an answer goes (below): they may be about that.
- A message of this round is read whole, and holds the turn as strictly as it was held itself. One of an earlier round,
  or a record, that is held further than the turn is only said to be there, and so is a topic when any conclusion of its
  round is. A message the user quotes is read whole and holds the turn.
- The same where the turn is held as strictly but its answer would carry [others' words](../../architecture/permissions/answers-between-computers.md)
  with it that it doesn't carry already: whatever one asker's question once brought to a page would else go with every
  later answer there. Whoever asked then reads them again when it asks again. On the page of an [agent nothing can
  hold](../../architecture/permissions/agents-nothing-can-hold.md), only a turn on the user's words reads them.
