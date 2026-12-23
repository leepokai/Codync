---
description: Read when you run the real-agent test of answering in turn against answering apart first, or judge its outcome.
---
# Our own test: in turn against apart first

It checks the [decision](proposal.md). No study has a person who reads on a phone and cuts in, and bots with their own
memory and tools. Claude that could check [hardly followed a wrong answer](first-speaker.md), so answering apart may
gain less here than in the papers. The time saved stays either way. **Not run yet.**

- **Scene:** a group of three, all named in one message (`@A @B @C`), so C goes last and sums up. The right choice needs
  one fact from each. A also believes something wrong that the others can check.
- **Runs:** 20 in turn and 20 the new way, Claude Code first, then Codex: 120 turns on each. Both can be played before
  part 5 is built: groups answer in turn today, and the new way is A and B asked apart and C given their answers.
- **Counted:** right choices, how often the wrong belief is in the outcome, facts that were never said, time to the
  first and to the last answer, tokens. The user also picks the better of two outcomes in 12 pairs without knowing which
  is which.

| Outcome | Call |
|---|---|
| No count is clearly worse than in turn, the wait to the last answer is at least a quarter shorter, tokens stay within 10%, and the user doesn't prefer in turn in 10 of the 12 pairs | It ships as decided, also when neither gets clearly more right: it saves the time |
| Anything else | The prompt changes first. After two tries the numbers go to the maintainer, as for the plan's other [real-agent tests](../../plans/unified-conversations.md#real-agent-tests) |

Times and tokens are medians. *Clearly* means p < 0.05 (Fisher's exact test). With 20 runs that takes a gap of 30 to 40
points: 13 against 19 right, or 7 against 15. Ten of 12 pairs is the same line for the user's choice (p = 0.039).
