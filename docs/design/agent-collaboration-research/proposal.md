---
description: Read before building part 5 of unified conversations (several recipients and groups), or changing the order in which bots answer.
---
# Proposal: those asked answer apart, the last one reads them all

**Proposed 2026-12-23, not decided.** The [plan](../../plans/unified-conversations.md) is unchanged and says "in turn".

1. **Nobody named: one member answers.** As planned.
2. **Several asked, by `@all` or by name: all but the last answer at the same time and don't see each other's answers.
   The last one reads them all,** gives its own view, and says where they agree, where they differ and which way it
   would go ([why](one-that-reads-all.md)). Of those asked, the last is the one that answered there last, else the
   first in the list, as when nobody is named. When a bot asks several, all of them answer at once, and the turn the
   plan already gives the asker reads them.
   - As many turns as in turn. The wait is the slowest answer plus the last one, not the sum. Two members: no change.
   - The first answers are views, not work: a member that would change files says so, and starts once the last one has
     spoken. Agents that can't see each other [take the same job](turn-order.md#dividing-one-piece-of-work).
   - One that fails, or takes longer than the ten minutes the plan gives a turn, doesn't hold up the last one.
   - Everything after that stays in turn, as planned.
   - What it costs: the user can't stop after the first answer and save the others' turns. The page has to name
     everyone who is answering; today `Hub::group_runtime` names the first busy member it finds.
3. **Facts first.** Each starts with what it knows or has checked that the others may not (its memory, its folder, its
   tools) and names one thing that speaks against its view. The last one checks a claim before it builds on it. Prompt
   guidance, worth having [whatever the order](shared-record.md#what-only-one-member-knows-gets-lost).

Considered instead: a wrap-up turn of its own after all have answered (one more turn for every question); in turn, with
the earlier answers held back until a member has its own (as good against following, but no time saved). Not worth
building: everyone at once with nobody who reads them all, a fixed lead, asking each member whether it wants to speak,
more rounds until they agree.

| Part of the plan | Change |
|---|---|
| 1. Rounds | None. A side already has its own read mark, so several turns at once need no new data |
| 2. Records, 3. Threads and their work | None. One writer per task is what the research asks for |
| 4. What comes back | None. Conclusions only is right for the home, as long as they say what was ruled out and how sure it is |
| 5. Several recipients and groups | Points 2 and 3, with the exception to *one speaker at a time on a page* listed under [What stays different](../../plans/unified-conversations.md#what-stays-different). The manual says about three members are enough |
| 6. Release | [Our own test](our-own-test.md) joins the [real-agent tests](../../plans/unified-conversations.md#real-agent-tests) |
