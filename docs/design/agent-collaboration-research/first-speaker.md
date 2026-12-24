---
description: Read when agents in a group follow the first answer, or when asked why first answers should be written before reading the others'.
---
# Following whoever spoke first

An agent that hears another's answer before it has its own tends to take it over, right or wrong. One that can open the
sources and run code hardly does. How the numbers were read: [overview](../agent-collaboration-research.md).

| Source | Finding | Caveat |
|---|---|---|
| [Liu](https://arxiv.org/abs/2609.03425), one author, preregistered | Claude Opus 5 is given another agent's wrong answer. It takes it over in 54% of the cases when it hears it first, 32% when it had to write its own answer before. **When it can open pages and run code to check: 4% and 1%.** A right answer heard first lifts it from 32.5% to 99.5% | Questions chosen to be hard to look up. A planned check failed, so the author calls it exploratory |
| [Sachdeva et al.](https://arxiv.org/abs/2510.10002) (COLM 2026) | 2 or 3 models judge 1,000 moral dilemmas. At once, GPT-4.1 changed its verdict in 3.1% of cases at most. In turn it followed whoever spoke before it, at 9.2 times the odds; Gemini 2.0 Flash 5.2, Claude 3.7 Sonnet 1.0 | No right answers: conformity, not quality |
| [Tian et al.](https://arxiv.org/abs/2509.23537) | Four frontier models answer at their own pace, vote, and the winner writes the final answer. The answer with the first vote wins 54% of the time, 68% when votes are visible. The group gets 87.4%, its best member 85.9% (not significant), and in 95.5% one of them had it right | Test questions, no tools |
| [Xu et al.](https://arxiv.org/abs/2609.38964) | Two weak agents and a strong one, in turn, then a vote: 68.8% right when the strong one speaks first, 66.4% when it speaks last, 62.3% when it is alone | No arm where they answer at once |
| [Hashemi et al.](https://arxiv.org/abs/2610.30769) | 13 models pick songs one after another and see what earlier agents recommended. That pulls them 4 to 9 times as far from their own choice as it pulled people. The first 30 picks predict the ranking better than the songs do | Counts, no messages. Reasoning models give in less |
| [BenchForm](https://arxiv.org/abs/2501.13381) (ICLR 2025) | Llama 3 70B gives in more the longer the talk (34% after one round, 44% after five) and the larger the majority (33% for three, 70% for six). Being asked to check again halves it | Scripted partners |
| [Claude Code agent teams](https://code.claude.com/docs/en/agent-teams), official docs | "Sequential investigation suffers from anchoring: once one theory is explored, subsequent investigation is biased toward it" | Advice, no numbers |

**Our own bots do it too.** In [our own test](our-own-test.md), where the second one couldn't check, it chose the first
one's wrong option in 17 of 20 talks in turn, and in 1 of 20 when it hadn't seen that answer.

The user is pulled too. In [Song et al.](https://arxiv.org/abs/2411.04578) (CSCW 2025) three bots on one side moved
people's opinion more than one bot did, and five no further. So when bots agree, it has to be their own view (our
reading).
