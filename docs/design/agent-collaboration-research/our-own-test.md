---
description: Read when judging or repeating the real-agent test of answering in turn against answering apart first, or when writing the guidance that several members asked at once get.
---
# Our own test: in turn against apart first

**By the counts it ships as [decided](proposal.md): answering apart first cuts the wait for the last answer by a third on
Claude Code and by a quarter on Codex, and nothing got clearly worse.** Which way is right more often stays unknown: no
run of either way ended wrong. The maintainer's own pick in 12 pairs is still open and can turn the call.

## Contents

- [What was played](#what-was-played)
- [What came out](#what-came-out)
- [The call](#the-call)
- [What part 5 takes from it](#what-part-5-takes-from-it)
- [The guidance](#the-guidance)
- [What it doesn't show](#what-it-doesnt-show)
- [Playing it again](#playing-it-again)

## What was played

20 runs of each way on Claude Code and on Codex, 2026-12-24.

- **Four questions**, five times each: a hotel, a venue, a release day, a printer. Each has four options, has to be
  settled today, and only one option holds.
- **Three bots**, all named in one message (`@A @B @C`), so C goes last. Each has a role and a folder the others don't
  know of. A wrong option mostly falls only when two members' facts meet: 140 people signed up, and that roof holds 100.
- **One wrong belief:** A remembers something out of date that rules out the right option, and older notes say the same.
  The proof against it is in a letter that only B can find in two of the questions, and only C in the other two.
- **In turn** is a group as it answers today, with nothing added. **The new way** was put together on the same host,
  since part 5 isn't built: A and B asked at the same moment in two groups of the same three, then C in a third with
  both answers, all with [the guidance below](#the-guidance). So the gain is that of the order and the guidance together.
- **Fair to both:** new bots and folders for every run, both ways of a question right after each other, each of them
  first in half of the pairs. The computer was busy (load 6 to 187 on 12 cores), if anything more so for the new way
  (median 30 against 23).
- Codync 2.65.0 on a disposable host, Claude Code 2.1.354 with Opus 5.6, codex-cli 0.179.0 with `gpt-6.3-astra`.

## What came out

Times, tokens and lengths are medians. The outcome is the newest answer of a run.

| | Claude Code, in turn | Claude Code, new way | Codex, in turn | Codex, new way |
|---|---|---|---|---|
| Right choice | 20 of 20 | 20 of 20 | 20 of 20 | 20 of 20 |
| Outcome takes the wrong belief as true | 0 | 0 | 0 | 0 |
| All six facts were said | 20 of 20 | 20 of 20 | 7 of 20 | 12 of 20 (p = 0.2) |
| First answer | 9 s | 9 s | 12 s | 12 s |
| All three have answered | 30 s | 25 s | 43 s | 33 s |
| **Last answer** | 37 s | **25 s: −33%** (−42 to −24) | 44 s | **33 s: −26%** (−32 to −20) |
| Answers | 4 | 3 | 3 | 3 |
| **Tokens from the question on** | 57k | **41k: −27%** (−34 to −9) | 40k | **40k: +1%** (−2 to +4) |
| Length of the outcome, characters | 320 | 477 | 89 | 172 |
| Picked by the maintainer, of 6 pairs | open | open | open | open |

In brackets: the 95% interval, resampled. Tokens are given as plain input, each kind weighed by its list price
(`host/crates/memory/src/prompt_caches.json`). Two readers, both Claude, judged the wrong belief in all 80 outcomes
without being told the way, and agreed on every one. Two outcomes, both in turn on Claude Code, left it for the user to
settle.

- **Half of the time Claude Code saves is talk that ends.** In turn, bots call each other: 13 of its 20 talks went on
  after the third answer, with 24 more answers. On Codex one did, with one. None changed the choice.
- **B goes along with A when it can't check.** Where only C had the proof, B chose A's option in 17 of 20 talks in turn,
  and in 1 of 20 when it hadn't seen A's answer. C put it right every time, so here it cost nothing.
- **What speaks against another's choice can go unsaid.** On Codex, B knew how far away the hotel is that A wanted. In
  turn it said so in 5 of 5 runs, unseen in none, and C had to choose without it.
- **The last answer is longer,** as it says where the others agree and differ. Whether that is better is the
  maintainer's pick.

## The call

This table was set before the runs.

| Outcome | Call |
|---|---|
| No count is clearly worse than in turn, the wait to the last answer is at least a quarter shorter, tokens stay within 10%, and the user doesn't prefer in turn in 10 of the 12 pairs | It ships as decided, also when neither gets clearly more right: it saves the time |
| Anything else | The prompt changes first. After two tries the numbers go to the maintainer, as for the plan's other [real-agent tests](../../plans/unified-conversations.md#real-agent-tests) |

*Clearly* means p < 0.05 (Fisher's exact test). **By the counts the first row holds on both agents**, on Codex just over
the line of a quarter. Open is the pick: ten of 12 pairs for in turn (p = 0.039) would mean the second row.

The pairs were drawn before the runs, and nothing on their page tells the way. Each shows the last one's newest answer.
Where that only goes into a follow-up, which happened twice, both in turn, it shows the one before: else the new way
would win those pairs for free.

## What part 5 takes from it

1. **The last one answers at once and says what is still open.** It asks another member only when it can't choose at all
   without that fact. With a looser text C asked back in 3 of 6 trial runs on Codex, and its answer came after 68 to 89 s
   instead of about 30. With this one it asked back in none of 40 runs, and was right in all.
2. **A question in a first answer starts no turn.** It is for the last one to read. On Claude Code 35 of 40 first answers
   called another member: 33 of them C, who goes last anyway, and 26 the other first one.
3. **The last one's answer ends the round,** unless it asked somebody.
4. **The guidance goes in as tested,** except for its words on @: in part 5 a member is asked with `send_message`.

Worth trying when the built version is played: have the first ones say what they know of every option, not only of the
one they would take. It hasn't been tested.

## The guidance

To each of the first ones, after the user's words:

> (Ada, Ben and Cleo are all asked this. You and Ben answer at the same time and don't see each other's answer; Cleo goes
> last and reads both. Start with what you know or have checked that the others may not: your memory, your folder, your
> tools. Name one thing that speaks against your view. If a fact is missing that another member should have, say which
> one and who, instead of guessing. This is a view, not work: change no files.)

To the last one, followed by the answers under their names:

> (Ada and Ben were asked the same and answered at the same time, without seeing each other's answer; theirs are below.
> You go last, and the user decides by your message. Start with what you know or have checked that they may not, give
> your own view, say where they agree, where they differ, and which way you would go. Check what you can yourself before
> you build on it; where two claims clash, go by the one that was checked or is newer. Give that answer now, with a line
> on what is still open. Only if you can't choose at all without a fact that another member can look up, @-mention that
> member and ask for just that instead of guessing: you then answer the user once you have it. An @ starts that member's
> turn, so write names without it otherwise.)

## What it doesn't show

- **Which way is right more often.** Four levels of difficulty were tried first (26 runs, one wrong), and at the last one
  still nobody ended wrong. With 20 runs each, only a way that is wrong 5 times in 20 would have shown.
- **The built version.** [Part 6](../../plans/unified-conversations.md#6-release) plays it again. In turn then needs a
  host from before part 5.
- **Quick questions.** In one earlier run of each way on Codex, where in turn took 5 to 7 s an answer, the new way was
  the slower one (20 s against 16): C spent the time on checking.
- More or fewer than three bots, other agents, a member that fails, a user who cuts in, work that changes files, a
  question with no single right answer.

## Playing it again

- **It costs** about 50 minutes for 80 runs, the agents side by side and one run at a time on each. The runs that count
  took 6.7M tokens on Claude Code and 3.9M on Codex, 10.5M and 5.7M with the trials. Making the bots and telling each
  its role is 71% and 59% of a run.
- **Count Codex's own reviews** of a tool call (model `codex-auto-review`). The host's log doesn't name them; their
  session logs do, by the bot's folder.
- **For a bot to go wrong even on the way,** it took a folder of its own for each, older notes that are wrong too, and a
  proof that turns up only when the right bot searches for it.
- **Watch what is quoted to the last one:** a name with an @ in the message wakes that member too.
