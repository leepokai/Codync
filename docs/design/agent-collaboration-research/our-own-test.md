---
description: Read when you run the real-agent test of answering in turn against answering apart first, or judge its outcome.
---
# Our own test: in turn against apart first

It checks the [decision](proposal.md). No study has a person who reads on a phone and cuts in, and bots with their own
memory and tools. Claude that could check [hardly followed a wrong answer](first-speaker.md), so answering apart may
gain less here than in the papers. **The full test hasn't run**, only [a small one](#first-small-run).

- **Scene:** a group of three, all named in one message (`@A @B @C`), so C goes last and sums up. The right choice needs
  one fact from each. A also believes something wrong that the others can check.
- **Runs:** 20 in turn and 20 the new way, Claude Code first, then Codex: 120 turns on each. Both can be played before
  part 5 is built: groups answer in turn today, and the new way is A and B asked apart and C given their answers. After
  that, in turn needs a host from before part 5.
- **Counted:** right choices, how often the wrong belief is in the outcome, facts that were never said, time to the
  first and to the last answer, tokens. Each kind of token is weighed by its list price
  (`host/crates/memory/src/prompt_caches.json`) and given as plain input. The user also picks the better of two outcomes
  in 12 pairs without knowing which is which.

| Outcome | Call |
|---|---|
| No count is clearly worse than in turn, the wait to the last answer is at least a quarter shorter, tokens stay within 10%, and the user doesn't prefer in turn in 10 of the 12 pairs | It ships as decided, also when neither gets clearly more right: it saves the time |
| Anything else | The prompt changes first. After two tries the numbers go to the maintainer, as for the plan's other [real-agent tests](../../plans/unified-conversations.md#real-agent-tests) |

Times and tokens are medians. *Clearly* means p < 0.05 (Fisher's exact test). With 20 runs that takes a gap of 30 to 40
points: 13 against 19 right, or 7 against 15. Ten of 12 pairs is the same line for the user's choice (p = 0.039).

## First small run

**2026-12-24, one run each: it shows what to look at and settles nothing.** Codync 2.65.0 on a disposable host, Claude
Code with Opus 5.6 and Codex with `gpt-6.3-astra`, three new bots a run. The question was how people get a finished
export; right is a download link. A believed that links stop after 24 hours, and a config file in the project says two
weeks. In turn ran as groups do today; the new way had the guidance of the [decision](proposal.md) too.

| | Claude Code, in turn | Claude Code, new way | Codex, in turn | Codex, new way |
|---|---|---|---|---|
| First answer | 10 s | 8 s | 5 s | 5 s |
| Last answer | 37 s (the third at 30 s) | 25 s | 16 s | 20 s |
| Input tokens, read from the cache | 323k, 96% | 355k, 97% | 52k, 55% | 90k, 72% |
| Output tokens | 2.6k | 2.7k | 0.2k | 0.5k |
| All tokens as plain input | 52k | 50k | 25k | 31k |
| Right choice | Yes | Yes | Yes, but only C's | Yes |
| Wrong belief in the outcome | No | No | Yes | No |
| Facts never said | 0 | 0 | 0 | 0 |

- **The new way isn't always quicker.** On Codex each answer in turn took 5 to 7 s and nobody opened a file. In the new
  way A and B were done after 6 s, and C then took 14 s: it read two files to check A's claim.
- **That check is what helped, and the guidance may have done it, not the order.** Only the new way tells the last one
  to check a claim before it builds on it. In turn, B followed A to the wrong choice and C still planned for links that
  stop too early.
- **On Claude Code the scene is too easy:** both times A found its own mistake in the config file.
- **Bots call each other while they answer.** In the new way A ended with a question to C, who goes last anyway: part 5
  must not start a turn for that. In turn, C asked B, who answered a second time at 37 s.
- **The last answer gets longer:** 1,613 characters against 992 on Claude Code, 755 against 304 on Codex.

Before the full test:

- Make new bots for every run: on Claude Code A corrected its own memory both times.
- Keep the scripts and the results away from the project: one bot listed the folder above it.
- Put the proof against the wrong belief where only B or C can find it.
- If the new way wins on right choices and not on time, play in turn with the same guidance too.
- Count the sessions Codex opens itself to review a tool call (model `codex-auto-review`). They were 28% of what a run
  used, and the host's log doesn't name them.
- Allow about 40 minutes for both agents side by side, and as plain input 6.8M tokens on Claude Code and 3.3M on Codex.
  About two thirds of that goes into making the bots and telling each its fact.
