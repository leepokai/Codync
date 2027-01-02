---
description: Read when changing the size a Claude Code conversation compacts at, or when a turn ends with "Autocompact is thrashing".
---

# A size too small for what a summary leaves

A *Summarize long chats* size also goes to Claude Code ([the agent's own threshold](../context-and-memory.md)), which
compacts about 33k under it. What a summary leaves depends on the bot, not on the size: its instructions, its tools and
the messages Claude Code keeps. In #1626 that was 140k to 196k, so at 200k it compacted at 169k with 154k left, again
every 7 to 9 model calls, and some turns ended with "Autocompact is thrashing", which blames a large file.

- **What a summary left** is the first model call's context after it (`native::claude::Reader::measures`), recorded
  during the turn (`Actor::track_usage`): by the turn's end the context has filled up again. A session reopened after
  a compaction reports its first call too.
- **The rule** (`Conversation::raise`, in `codync_mem`): when that is 60% or more of where Claude Code compacts, the
  conversation gets the size at which it is 60%, rounded up to 10k and held to the model's window. 154k left at 200k
  gives 290k. At 300k there was room, and nothing changes. 60% is the loop guard's own share. Claude Code tells the
  window as a turn ends, so in a session's first turn the size is raised then.
- **When it applies:** the agent starts again with it before the next turn that finds no work of its own in the
  background, and none that just ended still to be told (`restart_when_free`), in the same session. The running turn
  keeps the old size: Claude Code reads its settings as it starts. A chat compacted while idle before that gets it from
  the start that follows.
- **Whose it is:** the conversation's alone (`raised` on its `compaction.<bot>.<session>` record). The bot's setting
  stays, and a larger one the user picks wins. The host's own end-of-turn threshold follows the raised size.
- **What the user sees:** a line in the chat with the three numbers. A turn that still ends with Claude Code's error
  says that the size is too small, and what comes next.
- **Only Claude Code.** Codex gets the size as it is: the reporter's 200k worked there.
- **Not under 100k:** Claude Code takes no such size, so none is raised and its error stays as it is.
- **Limits:** a new session starts at the user's size and is raised at its first summary. In a window with no larger
  size the error asks for a larger size or Auto.
- **PostHog:** `compact_size_raised`, and `context_compaction_failed` with `size_too_small` (the bug itself) or
  `thrashing` (no size set).
