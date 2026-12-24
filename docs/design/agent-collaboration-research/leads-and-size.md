---
description: Read when you decide whether a group of agents needs a lead, how many agents are worth their tokens, or how one's mistake spreads.
---
# A lead or none, and how many

The kind of work decides more than the shape of the team. A lead stops the others' mistakes and passes on all of its
own. One agent is enough when it can do the job; past about five, more agents bring little. How the numbers were read:
[overview](../agent-collaboration-research.md).

| Source | Setup | Finding | Caveat |
|---|---|---|---|
| [Kim et al.](https://arxiv.org/abs/2512.08296) | 260 setups at one token budget, 6 kinds of agent work | Finance questions that split cleanly: 81% better than one agent with a lead, 75% without, 57% when nobody talks. Browsing: 0%, +9%, −35%. Planning step by step: 39% to 70% worse whatever the shape. Fixing code: 2% to 15% worse. Nothing is gained once one agent gets 45% right | With a fixed budget, each of many agents has little room to think |
| [Peng et al.](https://arxiv.org/abs/2610.17751) | 5 agents (Qwen3 80B) | Something between a lead and none is best in 5 of 6 settings. A lead does better where steps build on each other, none in 2 of the 3 where parts are separate | 2 or 3 runs. The mixes also split the work differently |
| [Xie et al.](https://arxiv.org/abs/2603.04474) | Errors planted in a team with a lead (LangGraph) | A worker's error reaches 9.7% of the results, the lead's own all of them | |
| [PACE](https://arxiv.org/abs/2611.17610) | Nine studies checked again | Against one model asked several times, or given the same budget, groups aren't ahead in 74% of the comparisons | |
| [Shen et al.](https://arxiv.org/abs/2505.23352) | 5 to 9 agents, exam questions | From 5 to 9: 0.9 to 1.7 points more for 3.7 to 5.5 times the cost. One wrong answer spreads up to 19% less along a chain than when everyone reads everyone | GPT-3.5 |
| [Li et al.](https://arxiv.org/abs/2606.00655) | 1 to 8 agents in turn | Best around 3 to 6, then worse, also when the text is kept equally long | 17 questions a subject |
| [Wang et al.](https://arxiv.org/abs/2611.13254) | 95 failed runs read in full | In 72% the evidence against the mistake was already there, and in 88% of those nobody acted on it. Another agent raised it in 3 runs | Labeled by a model |

Kim et al.'s well-known numbers, errors amplified 17.2 times without a check and 4.4 times with a lead, count wrong
steps in the traces. In the results it is 1.1 to 1.3 times.
