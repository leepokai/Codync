# Conversation evaluation

How bots on real agents talk to each other ([conversations](../../docs/features/conversations.md)). Tests with
stand-in agents cover delivery, restarts and levels; whether a model follows the guidance, and what a talk costs, only
a real one shows.

- `run.py`: short scenes, each with bots of its own. It says what a user would, waits until none of them works any
  more, and checks what the host kept: who was asked, what came back, how many turns it took.
- `usage.py`: what a talk costs. Forks of a chat that just spoke, of one that was quiet for over an hour, condensed
  meanwhile and not, and of a thread, from the agents' own session logs.

| Scene | Passes when |
| --- | --- |
| `right_one` | The bot the user described is asked, no other, and its answer reaches the user |
| `on_their_page` | On the page of two bots, one asks the other with a message, not with a bare @, and the answer comes |
| `longer_work` | The bot asked hands the work to a thread, and the real answer still reaches the user |
| `change_midway` | A change the user makes to running work is followed, in the same task |
| `asks_a_working_thread` | A question about running work reaches its thread and is answered, and the work goes on |
| `more_once_it_ended` | More of work that ended is done by its own thread, as the same task, and reaches the user |
| `thread_asks_its_bot` | A thread that lacks something its bot heard since asks for it and goes on with the answer, with one thread at a time |

Each also fails when its bots took more than 12 turns without the user.

Run them on a disposable host with agents that are installed and signed in, since they create and delete bots and use
real usage. Its output goes to a file, which the turns and the usage are counted from. `CODYNC_BUILT_IN_SCHEDULES=on` has
a development build do what a released host does by itself, which condenses the chats that rest:

```sh
CODYNC_HOME=/tmp/eval-home CODYNC_BUILT_IN_SCHEDULES=on host/target/debug/codync-host serve --port 19555 \
  > /tmp/eval-host.log
tools/conversation-eval/run.py --home /tmp/eval-home --log /tmp/eval-host.log --runs 5
tools/conversation-eval/run.py --home /tmp/eval-home --log /tmp/eval-host.log --backend codex --only longer_work
tools/conversation-eval/usage.py measure --home /tmp/eval-home
tools/conversation-eval/usage.py measure --home /tmp/eval-home --backends claude --model haiku --parts 3 \
  --tokens 13000 --condense-from 50000  # the same round on a small chat, for less
tools/conversation-eval/usage.py report --home /tmp/eval-home --log /tmp/eval-host.log
```

`run.py` prints how many runs of each scene passed, its turns (median and most) and why a run failed.
`<home>/conversations.json` keeps every run. The numbers each release is held to are in the plan's
[real-agent tests](../../docs/plans/unified-conversations.md#real-agent-tests).
