---
description: Read when several agents answer apart and you decide who puts their answers together, one that reads them all, a vote or nobody.
---
# Answers made alone, then one that reads them all

The best supported way to use several agents on one question. The one that reads them all should have a view of its own,
and mustn't lean on the order of the answers. How the numbers were read: [overview](../agent-collaboration-research.md).

| Source | Finding | Caveat |
|---|---|---|
| [SWR-Bench](https://arxiv.org/abs/2509.01494) | 1,000 real pull requests: ten separate reviews by one model, merged by one more call, raise F1 from 15.3% to 21.9% and find 2.2 times as many of the real problems. Five are nearly as good | No arm in turn |
| [Fu et al.](https://arxiv.org/abs/2606.05670) | Six multi-agent workflows against one agent (GPT-4.1), 10 test sets. Only the one that answers apart and merges is better: 3.1 points at 1.3 times the tokens. One that talks in turn is 1.7 points worse at 4.3 times | Whole packages, not one change at a time |
| [Tran and Kiela](https://arxiv.org/abs/2604.02460) | At the same thinking budget, two who answer alone, criticize each other and leave the answer to a third are "the most consistently strong" group: 0.420, one agent 0.427 | Multi-hop questions only |
| [Han et al.](https://arxiv.org/abs/2601.05606) | The one that reads them all does best when it weighs its own view most (GPT-4o 0.82), worse on the others' alone (0.69) or its own alone (0.77). It leans to answers from its own model | 7 agents, true or false claims |
| [Zhang et al.](https://arxiv.org/abs/2511.11040) (AAAI 2026) | It also leans to what is listed last: 22.8 points more with the right answer there (Qwen2.5-3B), 3.2 to 4.0 for GPT-4o-mini | 10 agents, one round |
| [PACE](https://arxiv.org/abs/2611.17610) | Against it: where answers can be counted, a vote does as well as debating them for a fifth of the tokens, and better than a model that merges them | Five copies of Llama 3.1 8B |

A vote needs options to count. What a group of bots is asked rarely has them (our reading).
