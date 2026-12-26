---
description: Read when bots go round in circles, when you set how long a talk may go on, or when their agreement is taken for proof.
---
# When to stop

After one or two rounds of replies, and sooner when nothing new was said. Talking longer rarely helps and can make the
answer worse. How the numbers were read: [overview](../agent-collaboration-research.md).

| Source | Finding | Caveat |
|---|---|---|
| [Becker et al.](https://arxiv.org/abs/2502.19559) (EACL 2026) | 3 agents, 7 turns: writing tasks got worse in 54% to 70% of the talks and better in 13% to 38%; reasoning and knowledge moved less than 9% either way. The main cause is no progress (35%) | One model (Llama 3.1 70B) |
| [Hu et al.](https://arxiv.org/abs/2510.12697) (NeurIPS 2025) | 7 judges answer at once, round by round. Stopping when nothing moves for two rounds costs at most 1 point against 10 rounds | Judging only |
| [Wynn et al.](https://arxiv.org/abs/2509.05396) (ICML 2025 workshop) | A talk after three answers against a plain vote on them: always worse on common sense (0.8 to 8.0 points), between 12.0 worse and 5.6 better on knowledge | Small models, 2 rounds |
| [Zhu et al.](https://arxiv.org/abs/2601.19921) (ACL 2026 Findings), [Wu et al.](https://arxiv.org/abs/2511.07784) | Talk pays when the first answers differ, and on hard questions | Small models; logic puzzles |
| [Hu et al.](https://arxiv.org/abs/2605.17885), preregistered | 30 or 60 turns of talk: no difference in the ideas (p = 0.72) | Ideas only |
| [MAST](https://arxiv.org/abs/2503.13657) (NeurIPS 2025) | Of the failures in seven systems, 15.7% are steps done again, 12.4% not seeing that the task is done, 6.2% stopping too early | Older models |

**Our own bots go on for nothing.** In [our own test](our-own-test.md) 14 of 40 talks in turn went on after all three had
answered, with 25 more answers, and none changed the choice.

**Agreement is no sign of being right.** In 99% of Becker et al.'s talks the agents first agree within two turns, and by
round two Hu et al.'s seven judges are nearly all right or all wrong.
