---
description: Read when you decide what agents in a talk may read of each other, or when facts only one of them had never came up.
---
# What everyone reads

One shared record for the talk, only the conclusion for those outside it, and what only one member knows said first.
How the numbers were read: [overview](../agent-collaboration-research.md).

| Shape | For | Against |
|---|---|---|
| **One record everyone reads** (a blackboard) | Three agents agree after 4.8 messages, against 7.0 passed along a chain, at similar quality ([J. Becker](https://arxiv.org/abs/2410.22932)). Helpers that volunteer on a board solve 2.0 to 4.5 points more tasks than ones a lead calls by name ([Salemi et al.](https://arxiv.org/abs/2510.01285)) | Everyone pays to read it, and everyone is pulled the same way: Salemi et al. keep the helpers' answers off the board "to prevent cross-influence", and still pay 1.8 times as much |
| **Private messages** | Cheap, and nobody else is swayed | The others decide without it. "Share full agent traces, not just individual messages", because decisions made unseen conflict ([Cognition 2025](https://cognition.com/blog/dont-build-multi-agents)) |
| **Only the conclusion goes back** | The main context stays small; it is how [subagents](products.md) report | What was ruled out, and how sure it is, gets lost. Agents "assume they share state with their children when they don't" ([Cognition 2026](https://cognition.com/blog/multi-agents-working)) |

## What only one member knows gets lost

In [HiddenBench](https://arxiv.org/abs/2505.11556) (15 models, 65 tasks) each agent holds facts the others lack, and
they talk in turn. They decide right in 30.1%; one agent with all the facts does in 80.7%.

- **The facts are what is missing.** With everyone's facts put into the first round for them, GPT-4.1 goes from 4% to
  93% (18 tasks).
- **Asking for them the right way does most of it.** Two rounds in which each gives one or two facts that matter and one
  reason the favorite may be wrong, then a last look at the evidence: 80% (the same tasks). Only being told to share
  everything: 47%, where one agent with all the facts gets 73% (3 tasks).
- **People fail the same way** ([Lu et al. 2012](https://doi.org/10.1177/1088868311417243)).
- **Models that reason** tend to share what supports their own view and keep back the rest
  ([Mansuri et al.](https://arxiv.org/abs/2609.38324)).

Codync's bots each have their own memory, folder and tools, so this is the finding that fits them best (our reading).
