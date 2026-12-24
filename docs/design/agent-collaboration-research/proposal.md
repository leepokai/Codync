---
description: Read before building part 5 of unified conversations (several recipients and groups), or changing who answers in a group and in which order.
---
# Decision: those asked answer apart, the last one reads them all

**Decided 2026-12-24**, and built with [part 5](../../plans/unified-conversations.md#5-several-recipients-and-groups) of
the plan. Until then a group [answers in turn](../../features/groups-and-replies.md). [Our own test](our-own-test.md)
with real agents confirms it, and the points it added are marked *tested*.

| The user writes | Who answers | Who goes last and reads the others |
|---|---|---|
| No name | One: the last that answered there, else the first in the list | Nobody |
| `@A` | A | Nobody |
| `@A @B @C` | Those three | C, the last one named |
| `@all` | Everyone | The last that answered there, else the first in the list |
| `@all @B` | Everyone | B |

1. **All but the last answer at the same time and don't see each other's answers. The last one reads them all,** gives
   its own view, and says where they agree, where they differ and which way it would go
   ([why](one-that-reads-all.md)). When a bot asks several, all of them answer at once, and the turn the plan already
   gives the asker reads them.
   - As many turns as in turn. The wait is the slowest answer plus the last one, not the sum: a third shorter on Claude
     Code and a quarter on Codex, with three members. Two members: no change.
   - *Tested:* the last one answers at once, with what is still open in its answer. A question in a first answer is for
     it to read and starts no turn. Its answer ends the round, unless it asked somebody.
   - The first answers are views, not work: a member that would change files says so, and starts once the last one has
     spoken. Agents that can't see each other [take the same job](turn-order.md#dividing-one-piece-of-work).
   - One that fails, or takes longer than the ten minutes the plan gives a turn, doesn't hold up the last one. When the
     last one fails, nobody takes over: the answers are there, and the user can name another to sum them up.
   - Everything after that stays in turn, as planned.
   - What it costs: the user can't stop after the first answer and save the others' turns. The page has to name
     everyone who is answering; today `Hub::group_runtime` names the first busy member it finds.
2. **Facts first.** Each starts with what it knows or has checked that the others may not (its memory, its folder, its
   tools) and names one thing that speaks against its view. The last one checks a claim before it builds on it. Prompt
   guidance, worth having [whatever the order](shared-record.md#what-only-one-member-knows-gets-lost).
   *Tested:* [the text to use](our-own-test.md#the-guidance).
3. **Ask, don't guess.** A member that lacks a fact asks the member who should have it, going by the others' names and
   descriptions. That one answers in the group; the asker reads it and then gives the user the answer. Or it passes, and
   the next one takes the question.
   - It matters most when the user names nobody: the one that answered last is woken, whether it knows or not. People
     did better with one that [takes everything and passes it on](who-speaks.md) than when they had to pick.
   - Prompt guidance, not a limit. Asking makes it three turns instead of one, so a member that knows just answers.
   - *Tested:* the one that goes last asks only when it can't choose at all without the fact. With a looser text half of
     its answers on Codex took two to three times as long, and were no more often right.

Considered instead:

- The last is always the one that answered there last, whoever was named. Dropped: the user couldn't pick who sums up.
- A wrap-up turn of its own after all have answered: one more turn for every question.
- In turn, with the earlier answers held back until a member has its own: as good against following, but no time saved.
- Not worth building: everyone at once with nobody who reads them all, a fixed lead, asking each member whether it wants
  to speak, more rounds until they agree.

| Part of the plan | Change |
|---|---|
| 1. Rounds | None. A side already has its own read mark, so several turns at once need no new data |
| 2. Records, 3. Threads and their work | None. One writer per task is what the research asks for |
| 4. What comes back | None. Conclusions only is right for the home, as long as they say what was ruled out and how sure it is |
| 5. Several recipients and groups | The table and the three points. The first is an exception to *one speaker at a time on a page* ([What stays different](../../plans/unified-conversations.md#what-stays-different)). The manual's text for it waits on the branch `docs/group-answers-manual`, to be merged with this part |
| 6. Release | [Our own test](our-own-test.md#playing-it-again) is played again on the built version, with the [real-agent tests](../../plans/unified-conversations.md#real-agent-tests) |
