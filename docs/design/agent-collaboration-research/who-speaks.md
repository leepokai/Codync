---
description: Read when you decide which bots answer a message in a group, whether a bot may speak unasked, or how much it may say to people.
---
# Who should speak

A name or an @ decides. Models judge badly when to speak, and people mind how much an agent says and how long it is. No
study here has one person among several agents that keep their own memory. How the numbers were read:
[overview](../agent-collaboration-research.md).

| Source | Setup | Finding | Caveat |
|---|---|---|---|
| [Clarke et al.](https://arxiv.org/abs/2401.07123) | 19 people, several assistants | One that takes everything and passes it on beats picking the right one yourself: usability 86 against 56, right results 71% against 57% | Older assistants |
| [Houde et al.](https://arxiv.org/abs/2501.17258) (IUI 2025) | 18 people in threes, one agent | 13 of 18 wanted it to answer only when named: it wrote too much, too often and too fast. A quieter version nine months later spoke up by itself, and no group switched that off | The model and the prompt changed too |
| [Inner Thoughts](https://arxiv.org/abs/2501.00383) (CHI 2025) | 4 agents talk; then 12 people in pairs with one | Guessing who speaks next is no better than chance unless somebody is named. Agents that weigh their own wish to speak were preferred in 82% of the comparisons. With people, the agent that mostly waits was rated worst by 7 of 12 | Small talk |
| [Quan et al.](https://arxiv.org/abs/2510.23904) (CHI 2026) | 20 people, several personas | One persona at a time, and the person lets it go on: more sense of control than a plain chat (5.8 against 4.4 of 7) | One model plays them all |
| [Perspectra](https://arxiv.org/abs/2509.20553) | 18 people, several personas | Threads plus @ to pick who answers: more critical thinking than one group chat, at the same mental load | One model plays them all |
| [Bhagtani et al.](https://arxiv.org/abs/2603.11409) (Interspeech 2026) | 8 models decide "speak or stay silent" in human talks | Mostly a coin toss, and most speak too often. The best gets 64% | People match what really happened in 60 to 66% |
| [Han and Zhang](https://arxiv.org/abs/2507.01701) | Experts around one board | Leaving it to each agent whether to act costs 2.9 to 4.5 times the tokens of a model that picks, for the same accuracy | No people |
