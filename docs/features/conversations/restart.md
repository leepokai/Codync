---
description: Read when a conversation is lost or repeated after a host restart, or before changing what 2.66.0 upgraded.
---
# Conversations and a host restart

The tables say how far every round was, so the next host takes them up from there (`rounds::restore`), once the bots
run:

| As the host stopped | The next one |
| --- | --- |
| A question that hadn't started | Asks it again, unless its recipient is gone or the user closed that way |
| The user's words a side hadn't read | Gives that side its turn |
| A side's turn whose agent ran on in its [shim](../../architecture/agent-shim.md) | Takes it over with its agent, for an outside party's question too. One the rules now hold lower than its agent runs is cut off instead |
| A side's turn that was cut off (without a shim, as on Windows, or after a crash took both) | Has it go on once in its session, told of the restart. It ends as "Interrupted by host restart" the second time, and when its session is gone, unless a report it was to read answers by itself |
| The turn of a group's bot on [another computer](../../plans/remote-computers-and-groups/groups.md) | Asks that computer for it again under the same id, however often this one restarts: it goes on there, or says how it ended. One that computer lost before it began is asked for once more |
| What an agent had left running in the background | Asks it once what became of it: that may have stopped with the agent |
| What whoever asked hadn't read (an answer, or that only work is left), reports, follow-ups, the user's choice on a card, a turn that looks stuck | Hands them on again, never twice |
| A [card](cards.md) that waits | Leaves it waiting |
| A letter that waited for a computer that is away | Sends the same letter again (its id, and the name it was signed with), for a day at most |
| A question another computer has | Takes its answer when it comes, past a rule made since, under the name that asked |
| What a home hadn't read of its [records](records.md) | Has it read them: with its next turn, or at once where that was asked for |

- No page runs before every side that was left running was taken over or let go.
- What goes on is held by the rules as they are now, also by those of a network that still comes up (`network::prepare`).
- **Nobody waits for good.** After the start, and on the watchdog's beat, `rounds::sweep` ends every question nothing is
  left to come for, and closes rounds nobody has a turn left in. `question_ended` with `lost` counts them and should
  stay at zero.
- **The first start of 2.66.0** moves the pages into rounds (`store/schema/into_rounds.rs`, schema 22), in one
  transaction. Installing it doesn't, since the older host may still run then (`Store::take_over`). A page that was held
  as a whole gives each of its messages that level, a word it can't read counting as Ask, and a pair's pages become one,
  in the order things were said, with the files sent there. What others had told a side or whoever asked holds what they
  asked or handed on then, and the rest of a talk that goes on. A conclusion on its way still reaches its home, and one a
  side had ready goes home at that start. What was asked is asked again or waits for its work by the rules above;
  otherwise it ends, and whoever asked hears so. Older messages belong to no round, and nobody answers them again.
