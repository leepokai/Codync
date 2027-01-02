---
description: Read when changing what an agent's summary of a chat keeps, the prompt Codex summarizes with, or how a project's own instructions for summaries reach an agent.
---

# What a summary keeps

Every agent gets one text on what a summary of its chat keeps (`chat::context::keep_list`), whoever starts the
compaction. It asks for no summary: that is the work of the agent's own prompt, which it comes after.

## The text

`codync_mem::compaction::KEEP`, then a line that `keep_list` builds from `prompt::Tag`:

- **An earlier summary stays as written** where it is still true. What is finished goes, and only what came after it is
  condensed: a summary condensed again at each compaction loses a little every time.
- **Word for word:** the user's latest request, and every "don't".
- **Exact:** paths, URLs, ids, the worktree, branch and pull request, and which checks passed on which commit.
- **Kept too:** decisions with their reasons, open tasks with the next step, each background job with its id and what to
  do when it ends, who said what in group chats, and what a thread is about.
- **Left out:** file contents, diffs and logs, with the name of the file or command that shows them again.
- **A project's or the user's own words** on what a summary keeps go first.
- **Left out as well:** what Codync's tags hold (`codync_instructions`, the profiles, `bot_skills`, `bot_memory` and
  their updates), since Codync gives it again after a summary. `codync_note` isn't among them: most notes are sent once.

It is guidance, not a guarantee, so the instructions given again still say that they replace earlier ones.

## How it reaches each agent

It stands in every opening, for an agent whose compact command takes no text and for a compaction the agent starts
itself. Beside that:

| Agent | What its summary is asked with |
|---|---|
| Claude Code | `/compact` and the text, which Claude Code adds to its own prompt. What a user types after `/compact` goes in its place |
| Codex, on a model its provider's server compacts (OpenAI with a ChatGPT sign-in or an API key, and Azure) | Nothing: the server takes no prompt, and gives the summary back encrypted |
| Codex, on any other model | [Its `compact_prompt`](#codexs-prompt) |
| Every other agent | Its own prompt alone |

### Codex's prompt

Codex's `compact_prompt` stands in for the whole of its own prompt, and it never tells that one. With only the text in it
the model was never asked for a summary, and the chat went on from whatever it answered. So the session request carries
the text in `_meta.codync.summaryKeeps`, and the adapter (`codync_agent::native::codex::summary`) opens each thread with a
`compact_prompt` of two parts: a task that asks for a summary, then the text.

- **The user's own prompt** goes in place of that task. `config/read` tells it, a trusted project's before the user's:
  `compact_prompt`, else what `experimental_compact_prompt_file` holds.
- **A Codex that doesn't answer `config/read`** keeps the prompt it has, which may be the user's. The text still stands in
  the opening.
- **No event tells of a bad summary:** Codex says neither what it asked nor what the model wrote. The upstream check's
  `summary-prompt` scenario reads the request each day ([upstream check](../../guides/test-stack/upstream-agents.md)).

## A project's own instructions

Claude Code reads `CLAUDE.md` and Codex `AGENTS.md` into the chat, so what a project says there of its summaries, as under
*Compact instructions*, is before the model when it summarizes, and the text says to follow it first. The same scenario
checks that it is there: on Claude Code for `/compact` and for a compaction it starts itself, on Codex for `/compact`.
