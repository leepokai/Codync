---
description: Read when you ask what a talk between bots and threads costs, or measure it again after changing rounds or forks.
---
# What a talk costs

**Measured** on one computer (Claude Code on a subscription, 2026-12-20 to 22), from what is already stored there: the
`turn usage` lines of `host.log` name each fork's session, and its own model calls are the ones no older transcript
holds. A cost is in tokens of plain input, output not counted: 2 for what is written to the cache for an hour, and
[the model's own price](../../architecture/agent-prompt-and-cache.md#1-how-a-turn-reaches-the-model) for what is read
from it, 0.05 on the Opus 5.5 and 5.6 of these forks.

| | |
|---|---|
| Forks | 41, each in its first round, its home's cache still warm: 90% or more of the first call read from it |
| Size of their homes | 88k to 327k, median 188k. The first estimate assumed 100k |
| Calls in the round | Median 3, at most 9 |
| **The whole round** | **Median 65k**, mean 88k. The 15 of a chat alone: median 71k, mean 91k |

**A chat that has been quiet for an hour** has lost its cache. That was so for 10% of the 433 tasks that ended since
October, and for 11 of the last three days' 52. A chat over 100k is condensed while it rests ([compact while
idle](../context-and-memory.md#idle-time-and-chat-size), on by default), to about 78k (median of 12 condensations), so by
calculation a fork of it costs about 130k. One of the median size that wasn't condensed costs about 340k. Any turn of
that chat pays this, a fork's or its own.

**Computed, not measured**, with each turn at the 65k above:

| Case | Today | After |
|---|---|---|
| One plain task | 2 turns, 130k | 2 turns, or 1 when nothing has to be said |
| A task with two questions and a one-sentence correction | 4 turns, 260k | 6 turns, 390k: a question's answer is read by the thread's fork first; `update_task` costs no turn of its own |
| The same, with the correction talked through first | 4 turns, 260k | 9 turns, 590k: a talk of one exchange costs what one question to a bot does. 8 turns, 520k, when the chat's fork sends the update itself |
| One question to a bot | 2 turns, 130k | 3 turns, 200k |
| Three members, nobody named | 3 turns | 1 when one answers, 3 with one more and a wrap-up |

**Codex forks pay for their chat once.** Of 32 in the same logs (November and December 2026), with a first call of 52k
to 199k tokens, 4 read at least 90% of it from the cache, 5 read 6% to 22%, and 23 read nothing, also when the chat had
rested for seconds only. Later calls of the same fork are cached.

**Checked in a sandbox** (2026-12-24, Claude Code; two chats of 100k tokens and a thread of 102k, each asked one
question by another bot). They ran on Haiku to save usage, and are priced as Opus 5.6 like the forks above
(`report --priced-as`):

| A fork's whole round | First call read from the cache | Written | Cost |
|---|---|---|---|
| Of a chat that just spoke | 99% | 1k | 14k |
| Of a thread that just worked | 99% | 1k | 8k |
| Of a chat after 70 quiet minutes, not condensed | 15% | 85k | 177k |
| The same, the chat condensed to 37k meanwhile | 56% | 16k | 33k |
| Of a thread after 70 quiet minutes | 20% | 84k | 169k |

| Its home's own next turn after that | First call read from the cache | Written | Cost |
|---|---|---|---|
| The chat, not condensed | 100% | 0.2k | 11k |
| The chat, condensed | 64% | 13k | 27k |
| The thread | 100% | 0.1k | 5k |

- **A quiet home pays for itself once.** What its cold fork wrote, its own next turn reads back. A condensed chat reads
  back only the start that all its sessions share, and still costs less.
- **Condensing pays.** A fork of a cold chat cost a fifth once the chat had been condensed while it rested.

**What a fork takes beside usage**: one agent with eight small helper processes, about 350 MB while its turn runs, gone
within a second of the round's end; and one session file about the size of its home's (0.3 to 0.8 MB here), which
Claude Code deletes with its old ones.

`usage.py` in `tools/conversation-eval/` measures all of it on a disposable host. If questions cost too much, the prompt
changes (more in the brief, fewer questions), not the path.
