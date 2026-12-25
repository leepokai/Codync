---
description: Read before changing at which level an answer goes back, above all to or from an agent on another computer, or when one is read too strictly, too freely or doesn't come because of its level.
---
# Answers between computers

Whoever answers may ask others on the way, so its answer can repeat what any of them said. It goes back at the level this
computer holds those others to. Part of [permissions](../permissions.md#message-levels); how letters travel is in
[codync-network](../../features/codync-network.md).

## What an answer carries

What others than whoever asked had said in its [round](../../features/conversations.md#rounds) by then. A round keeps
the levels of what was said and read in it apart by whose words they are (`Round::levels`, `store/rounds/levels.rs`):

- **What an outside party said**, by its page (as the rules hold that party).
- **What was asked from no page**, by where it was asked from (`rounds::place`): a bot's chat, a thread's task, or what
  another computer calls such a place. All that one bot asks another shares one page, so a chat and a thread of one bot
  are told apart here.
- **All else** together, as nobody's in particular: a report, or what an answer from another computer says others had told
  its writer.

Words keep whose they are wherever they go: what a fork asks on another page, and what it answers, brings the levels of
its round along under the same names (`Question::asked`, `Question::held`).

All of it holds each turn of the round (`Levels::strictest`). An answer goes back at all of it but what came from where its
question was asked (`Levels::besides`, kept as `Question::held`), since whoever asked said that itself. They are kept
apart also at the same level: by default two computers hold each other at *Auto*, and comparing levels wouldn't tell
whose words hold an answer. One nobody else had a part in carries none, however strict the two computers are with each
other.

On its page the answer is held by all its turn had read, also what came from whoever asked: a later round there may be
somebody else's.

The rules between a page's two sides are no part of it. How whoever asked reads the answer is its own computer's rule, read
as it is then (`team::heard`); here on one computer the question's own level counts too (`Question::level`).

**Over several rounds.** An answer to something asked in an earlier round brings along what held that one
(`Change::came_back`). Held words of an earlier round are read by a turn held as strictly, unless what it says to
whoever asked, or to an [agent nothing can hold](agents-nothing-can-hold.md), would carry somebody's words that it
doesn't carry already (`opening::Past`): then it is only told that they are there. So what others once said on a page
doesn't go with every later answer there. What a turn does read of them, and what a message of its round quotes, holds
the rest of the round, by whose words they were then.

**Why a question failed** may repeat the same words: an error can quote what an agent had read. Whoever hears why is
held to nothing by it, so it is told only where nothing holds the words others said on the way (`Question::why`). Else
a bot or thread here, and an agent on another computer, hears that no answer comes, and the user finds the reason in the
conversation on the computer that was asked. That letter carries no level, so a computer from before 2.65.0 takes it
too.

## What the letters say

- **A question** goes at the level of the turn that asked (`Letter::level`). Where that holds anything, it names where it
  was asked too (`meta.askedIn`: a page or thread's task of the asking computer, or `here` for a question back on the two
  sides' own page; `meta.askedRound`: the page's round, which a 2.65.0 host doesn't read). Each round is a place of its own, since a later one
  doesn't have what an earlier one held. The name tells that computer's questions apart and decides nothing about where
  an answer goes. A
  2.65.0 host also says how others' words in it are held (`meta.others`), which joins its level.
- **An answer** goes at what it carries, and says so (`meta.others`). One signed by another agent than the one that was
  asked is held by the rules for its sender beside that (`remote::replied`). One that names no level comes from an agent that
  can't: a coding agent's session, or a computer from before 2.65.0. Nothing is guessed for it: what a bot writes to
  either by itself brings no others' held words (the first gets [only its own](agents-nothing-can-hold.md) back, the
  second takes none).

## Where the level can't go along

A computer from before 2.65.0 can't read a letter with a level (`Node::reads_levels`), and one whose agent has no mode
careful enough refuses it (`Refused`). Then the asker hears why, in the host's words and with none of the answer's, also
when the letter had to wait for its computer first (`remote::send_back`, `remote::follow`), so nobody waits for good. A
*question* with a level waits for its computer to update instead, a day at most
([ceilings](../../features/codync-network.md#ceilings-auto-and-ask)).

A next host that has to hand an answer over again does so at the same level: the question keeps it.
