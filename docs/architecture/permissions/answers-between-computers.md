---
description: Read before changing at which level an answer to or from an agent on another computer goes, or when one is read too strictly, too freely or doesn't come because of its level.
---
# Answers between computers

A bot asked from another computer may ask others on the way, so its answer can repeat what any of them said. It goes back
at the level this computer holds those others to. Part of [permissions](../permissions.md#message-levels); how letters
travel is in [codync-network](../../features/codync-network.md).

## What an answer carries

Only what others than whoever asked said there, in the whole exchange:

- **What the side session read**, in the turn that answers or one before it (`Hold::others`, `conversation::with_others`).
- **What else was asked there meanwhile.** All that one bot asks another at one level shares one conversation, and so one
  session. A question from another conversation or thread counts at the conversation's floor, and one from a conversation
  also at what others had said to the session that asked it (`conversation::asked_there_too`). In a conversation with an
  agent elsewhere the second holds for that agent's questions alone: it has heard what a bot here asked it.

What holds the turn because of who asked stays home: this computer's rule for the asker, and the level its question
carried. How the asker reads the answer is its own computer's rule. The two are kept apart (`Hold::of_side`,
`Hold::message`), since by default both are at *Auto* and comparing levels wouldn't tell them apart. An answer nobody
else had a part in carries none, however strict the two computers are with each other.

**Why a request failed** may repeat the same words: an error can quote what an agent had read. Whoever hears why is held
to nothing by it, so it is told only where nothing holds the words others said on the way (`End::Unfinished`). Else a bot
or thread here, and an agent on another computer, hears that no answer comes, and the user finds the reason in the
conversation on the computer that was asked. That letter carries no level, so a computer from before 2.65.0 takes it
too.

## What the letters say

- **A question** names where it was asked (`meta.askedIn`: a conversation or thread of the asking computer, or `here` for
  a question back) and how others' words in it are held (`meta.others`), where either holds anything. Only the computer
  that answers knows what its session read and when the exchange ended, so it counts. The name tells that computer's
  questions apart and decides nothing about where an answer goes.
- **An answer** carries its level (`Letter::level`) and says so (`meta.others`). One that says nothing comes from an
  agent that can't count: a coding agent's session, or a computer from before 2.65.0. For those the asking computer
  counts (`remote::Waiting::insert`): while questions to such an agent wait side by side, what others had said to whoever
  asked one of them holds the answers to all. A question without an answer raises later ones for a week, since it may be
  lost there. That agent has heard it all, so none of it counts in an answer to it (`conversation::held_as_read`).

## Where the level can't go along

A computer from before 2.65.0 can't read a letter with a level (`Node::reads_levels`), and one whose agent has no mode
careful enough refuses it (`Refused`). Then the asker hears why, in the host's words and with none of the answer's, also
when the letter had to wait for its computer first (`remote::send_back`, `remote::follow`), so nobody waits for good. A
*question* with a level waits for its computer to update instead, a day at most
([ceilings](../../features/codync-network.md#ceilings-auto-and-ask)).

An answer that a restart has to hand over again is held as it was (`conversation::held_as_read`).
