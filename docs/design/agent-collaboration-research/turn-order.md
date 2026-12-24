---
description: Read when you choose whether several agents get one question in turn, all at once, or alone first and then together.
---
# In turn, at once, or alone first

It depends on the job. To judge or choose, most studies favor answers written alone first. To divide one piece of work,
and for ideas, agents do better when they see the earlier ones. How the numbers were read:
[overview](../agent-collaboration-research.md).

## The same question to the same agents

| Source | Setup | Finding | Caveat |
|---|---|---|---|
| [Kaesberg et al.](https://arxiv.org/abs/2502.19130) (ACL 2025 Findings) | 3 agents (Llama 3), yes/no reasoning questions | In turn, later agents "often only improve the answer from the first agent". When each drafts alone first, 3.3 points better. When they also get each other's answers only between rounds, 7.4 | One dataset for this part |
| [ChatEval](https://arxiv.org/abs/2308.07201) (ICLR 2024) | 3 agents (ChatGPT), 2 turns, judging the answers to 80 questions | In turn 60% right, at once 55%, at once with a summarizer 55% | The gap is 4 questions |
| [Hu et al.](https://arxiv.org/abs/2605.17885), preregistered | 3 agents, 240 ideas scored by people who didn't know who wrote them | Creativity 0.033 lower when each thinks alone than when each sees the earlier ideas and is told to differ (p = 0.008; the teams' average is 0.297) | No talk or wrap-up came after. Reasoning models hardly reacted to how a talk was arranged |
| [Chen et al.](https://arxiv.org/abs/2604.18005) (ACL 2026 Findings) | 3 agents, 1,000 research proposals per setting | Variety with GPT-5.1: in turn with everything visible 2.82, first round alone 2.53, the paper's "standard" talk 1.66 | Variety, not quality. The conclusion favors writing alone, the appendices don't |

## Dividing one piece of work

| Source | Finding | Caveat |
|---|---|---|
| [Dochkina](https://arxiv.org/abs/2603.28990), one author | 8 agents split a task: in turn 0.724, a lead hands out the roles 0.640, at once 0.503. Agents that can't see each other take the same role | Made-up tasks, a model as judge, nobody merged the parts |
| [Cognition](https://cognition.com/blog/multi-agents-working) (2026) | Several agents may think, one writes. Swarms without structure are "mostly a distraction" | A vendor's account |

## People

| Source | Finding | Does it carry over? (our reading) |
|---|---|---|
| Diehl and Stroebe 1987 | Groups of four that waited for their turn had about half the ideas of four people alone (55.7 against 106.0) | Partly: an agent forgets nothing while it waits, but the user loses the time |
| [Bernstein et al. 2018](https://doi.org/10.1073/pnas.1802407115) (PNAS) | Groups of three that met now and then found the best solution in 48.3%, always in contact 33.3%, never 44.1% (that last gap isn't significant) | The pattern does: apart first, then together |
| Rowe and Wright 1999 (abstract only) | Delphi (answers alone, a look at everyone's, then again) beat plain averaging in 12 studies and lost in 2, beat open talk in 5 and lost in 1 | Yes |
