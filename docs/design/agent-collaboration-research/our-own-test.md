---
description: Read when you run the real-agent test of answering in turn against answering apart first, or call its winner.
---
# Our own test: in turn against apart first

It settles the [proposal](proposal.md). No study has a person who reads on a phone and cuts in, and bots with their own
memory and tools. Claude that could check [hardly followed a wrong answer](first-speaker.md), so answering apart may
gain less here than in the papers. The time saved stays either way. **Not run yet.**

- **Scene:** three members and a question whose right choice needs one fact from each. The first also believes something
  wrong that the others can check.
- **Runs:** 20 in turn and 20 the new way, Claude Code first, then Codex: 120 turns on each. Both can be played before
  part 5 is built: groups answer in turn today, and the new way is two members asked apart and the third given their
  answers.
- **Counted:** right choices, how often the wrong belief is in the outcome, facts that were never said, time to the
  first and to the last answer, tokens. The user also picks the better of two outcomes in 12 pairs without knowing which
  is which.

| Outcome | Call |
|---|---|
| No count is clearly worse than in turn, the wait to the last answer is at least a quarter shorter, tokens stay within 10%, and the user doesn't prefer in turn in 10 of the 12 pairs | The new way, also when neither gets clearly more right: it saves the time |
| Anything else | It stays in turn |

Times and tokens are medians. *Clearly* means p < 0.05 (Fisher's exact test). With 20 runs that takes a gap of 30 to 40
points: 13 against 19 right, or 7 against 15. Ten of 12 pairs is the same line for the user's choice (p = 0.039).
