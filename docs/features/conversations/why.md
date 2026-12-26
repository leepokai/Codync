---
description: Read before you change the model of conversations (who talks, where, how others are reached, what comes home), for its five rules, what each is for, and every exception with its reason.
---
# Why conversations work the way they do

Every talk between agents is one kind of conversation: bot ⇄ bot, thread ⇄ thread, a bot ⇄ its thread, an outside party
⇄ a bot or thread, and groups. A group is the same as the others, except that the user takes part. How it works is in
[conversations](../conversations.md); a question it leaves open is settled by these rules.

## Contents

- [Five rules](#five-rules)
- [What each is for](#what-each-is-for)
- [What stays different](#what-stays-different)
- [Each part, question by question](#each-part-question-by-question)
- [The upgrade to 2.66.0](#the-upgrade-to-2660)

## Five rules

1. **Who talks.** Only the user speaks to a home. Everyone else talks with its fork, and a thread's work changes
   through its task.
2. **Where.** One page for each set of participants, with one open round on it. Everyone on it reads the same.
3. **How others are reached.** `send_message` wakes whom it names. Each turn answers the question that started it.
4. **How results come back.** Everything joins the round. Its fork reads it and hands its home what that should know.
5. **What stays behind.** One record per round. A conclusion is part of it, so nothing is told twice.

Agents get guidance, not limits ([guide, don't fence](../../architecture/overview.md#guide-agents-dont-fence-them)).

## What each is for

- **A change is talked through first** ([how](../work/updates.md#talking-it-through-first)). Words that drop into a
  working thread break its rhythm and can pull it off its task, and half-thought pieces stay in its context for the
  rest of the session. The price is the forks' turns, about what one question to a bot costs ([usage](usage.md)).
- **It is the same the other way.** A chat's fork reads a thread's report and hands the chat what it needs, with where
  the original is.
- **It can't deadlock.** A fork that waits for an answer is idle, so a new question wakes it. Ada asks Bo, Bo asks Cy,
  Cy asks Ada, and Ada asks Bo again: that last question joins Ada and Bo's open round, Bo answers it, and the others
  resolve in turn.
- **A stricter message makes the rest of its round stricter.** That is a cost: until the round settles, both sides ask
  the user before using tools. It is rare: 1 of 34 pages on one computer.
- **One matter reaches a home one way.** A conclusion is something to know, `update_task` something to do. Otherwise a
  thread would hear a change twice, and the first time before its chat, or the user, had decided.

### Nothing waits for itself

A question can wait for work, so two circles are cut:

- A thread asked, and what its question starts or updates is its own task, or one that follows it. That work can't end
  first, so the question doesn't wait for it.
- With one place (`maxThreads`), the work a thread waits for could never start if the thread kept it. So it gives the
  place up while it only waits, and is first in line once the answer is there.

## What stays different

| Difference | Reason |
|---|---|
| Whoever isn't allowed a message sees only that it is there; a fork runs at the strictest of the rules, the opener's level and what it read | Security |
| What a home reads of a stricter round has no topic, and its conclusions come framed. The user sees both. A bot's chat is never held | Security |
| Stricter words never become work: a fork held to a level can't hand out, update or steer it, or set a follow-up | Security: it would run later without that level |
| An outside party, and a bot on another computer, each have a page of their own with whoever asks them | Data isolation: the user's rules are per pair |
| A thread an outside app started can't reach its bot's groups | Data isolation: the user let the app talk to that bot, not to the group |
| What the user stopped, only the user takes up again. A name the user gave stays. The brakes in Limits hold. A routine is retried as the user set it | The user's choice |
| A routine's result is shown in the chat as it is | The user's choice: they asked for that message |
| A thread the user started can be asked by its bot, but not changed or stopped | The user's choice: it is theirs |
| Naming nobody, the user still wakes one member; a bot wakes nobody | The user's choice: they are never left without an answer |
| Several asked answer at once; [the last one named reads the rest](../../design/agent-collaboration-research/proposal.md) | The user's choice: separate views |
| A group's record lights no dot | The user's choice: they read it there |
| Letters and outside parties keep `replyTo` | Physical limit: their answer comes from another system |
| A home is woken with the original words when its fork failed | Physical limit: nobody was left to judge |
| A turn longer than ten minutes lets the next one speak; it isn't stopped | Physical limit: an agent can hang |
| An agent that can't fork starts a new session with the newest messages | Physical limit |
| A task that hasn't started can't be asked, and one whose session is gone can't be taken up again. Both answers say so | Physical limit: there is no session |
| A thread can't hand out work | A recommendation, not security: one list of work per bot, and reports one level deep |

## Each part, question by question

[Rounds](why-rounds.md) · [records](why-records.md) · [what comes back](why-what-comes-back.md) ·
[several recipients and groups](why-groups.md) · [new words for work](../work/why-updates.md) · [usage](usage.md)

## The upgrade to 2.66.0

Schema 22 (`store/schema/into_rounds.rs`), one transaction, tested on a copy of a real database too
(`CODYNC_UPGRADE_DB` compares the level of every message):

| What was there | Becomes |
|---|---|
| A page held to a floor | Each of its messages keeps that level itself: the stricter of its own and the page's. One that can't be read counts as Ask. The user's own words get none |
| Several pages of one pair | One: the page a side still speaks on, else one without a floor, else the oldest, takes in the others and what led to them, in order |
| What others had told a side or whoever asked | Holds their words, and what goes on there |
| A conclusion its home hasn't read | In the record of a settled round. It still wakes its home |
| What a side had ready but not settled | In an open round, which hands it home at the first start |
| A request that hadn't started | Asked again |
| One that had | Goes on where its turn still runs in its shim, or waits for the work handed out for it since. Any other ends, and whoever asked here hears so |
| Older messages | Without a round, above the first divider |

Schema 23 does the same for capsules and conclusions ([records](why-records.md)), 24 for who named and stopped a task
([new words for work](../work/why-updates.md)), and 25 for cards and a thread's questions.
