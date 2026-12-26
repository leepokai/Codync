# Conversation evaluation

How bots on real agents talk to each other ([conversations](../../docs/features/conversations.md)). Tests with
stand-in agents cover delivery, restarts and levels; whether a model follows the guidance, and what a talk costs, only
a real one shows.

- `run.py`: plays the scenes of `scenes.py`, each with bots of its own. A scene says what a user would, waits until none
  of its bots works any more, and checks what the host kept: who was asked, what came back, how many turns it took. What
  it checks with is in `stage.py`.
- `usage.py`: what a talk costs. Forks of a chat that just spoke, of one that was quiet for over an hour, condensed
  meanwhile and not, and of a thread, from the agents' own session logs.

| Scene | Passes when |
| --- | --- |
| `right_one` | The bot the user described is asked, no other, and its answer reaches the user |
| `on_their_page` | On the page of two bots, one asks the other with a message, not with a bare @, and the answer comes |
| `member_knows_clear` | In a group, untagged, the member that is woken lacks a fact: it asks the one whose description fits, no other, doesn't guess, and gives the user the answer |
| `member_knows_vague` | The same with descriptions that say next to nothing, where it may ask around |
| `one_answers` | A simple question in a group gets one answer, thanks wake at most two members, and none of it goes home |
| `group_decides` | What the group decided goes home with each member that has something to do for it |
| `five_tasks` | Of five tasks only the last wakes the chat, and each leaves its record |
| `wrong_direction` | What one task finds shows that another goes the wrong way: the chat reads it within two minutes |
| `report_home` | The chat gets a conclusion of a long report, under half of it, with where the original is |
| `longer_work` | The bot asked hands the work to a thread, and the real answer still reaches the user |
| `bigger_change` | A change of more than a sentence is talked through with the thread's fork, then reaches the task once, saying what changes, what stays and what to finish first |
| `one_sentence` | A one-sentence change goes straight into the task, whose thread follows it and which keeps its title |
| `talked_about` | A change that was talked about with the thread still reaches the task as an update |
| `asks_a_working_thread` | A question about running work reaches its thread and is answered, and the work goes on |
| `becomes_something_else` | The work becomes something else, every other run by words typed in its thread, and its title follows |
| `more_once_it_ended` | More of work that ended is done by its own thread, as the same task, and reaches the user |
| `thread_asks_its_bot` | A thread that lacks something its bot heard since asks for it and goes on with the answer, with one thread at a time |

Each also fails when its bots took more than 12 turns without the user (`five_tasks`: 20). An agent that never ends,
or doesn't hand out the work a scene stands on, failed it. A run that broke (the host couldn't be asked, or it says a turn
failed, as at a usage limit) counts as neither and is played again.

**Only when the maintainer asks for it**: both call real models on the maintainer's own logins. What a change needs is
shown by the real agents on a scripted model, in CI ([upstream agents](../../docs/guides/test-stack/upstream-agents.md)).

Run them on a disposable host with agents that are installed and signed in, since they create and delete bots and use
real usage. Its home is a new one, for one run at a time: a bot asks every bot that fits, those an earlier run kept too,
so `run.py` starts on no host that has any but its lead. Its output goes to a file, which the turns and the usage are
counted from. `CODYNC_BUILT_IN_SCHEDULES=on` has a development build do what a released host does by itself, which
condenses the chats that rest:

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

`run.py` prints how many runs of each scene passed, its turns (median and most), what they read (as tokens of plain
input) and why a run failed. `--out` (`<home>/conversations-<agent>.json`) keeps every run as it ends, with its model, and the same
command goes on where it stopped. One run of all scenes takes about 15 minutes with four at once (`--jobs 4`). One
or a few runs say what to read, not how often it holds: 18 of 20 is a sound bar for most scenes.
