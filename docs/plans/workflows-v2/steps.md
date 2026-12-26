---
description: Read before you change who does a workflow's step, its model or schema, how a run reaches a chat, or what a script may do. Proposed.
---

# Who does a step

Part of [workflows, version 2](../workflows-v2.md). Proposed.

## Contents

- [Three kinds of worker](#three-kinds-of-worker)
- [Models and effort](#models-and-effort)
- [When an agent can't answer](#when-an-agent-cant-answer)
- [Structured answers](#structured-answers)
- [Worktrees and agent types](#worktrees-and-agent-types)
- [Chats and results](#chats-and-results)
- [Where a run starts](#where-a-run-starts)
- [Beside Claude's own Workflow tool](#beside-claudes-own-workflow-tool)
- [Safety](#safety)
- [What the user sees](#what-the-user-sees)

## Three kinds of worker

| | One-off agent (default) | A bot (`bot:`) | A bot's thread |
|---|---|---|---|
| Knows | the prompt, the folder, the project's own instructions | also its instructions and memory | also its home chat |
| Runs on | `harness`, else `model`'s table, else the run's own list | the bot's agent and list | the bot's |
| Folder, permissions, connectors | the starter's | the bot's, held to the starter's level | the bot's |
| Good for | reading, checking, fixing, many at once | work that needs what the bot learned | work the user follows and talks to |
| From a script | yes | yes | no |

A thread is left out of scripts: it is a piece of work with a report, steering and a seat of its own, and a script
already has all of that around its steps. A bot that wants one calls `add_task`.

**The starter** is the bot that started the run. A run started on the Workflows page has the workflow's **Runs as**: a
bot, or an agent without one, with its folder, approvals and model, the same setup a
[thread without a bot](../../features/work.md#threads-without-a-bot) has.

A one-off agent keeps the starter's connectors and sandbox, and gets none of its memory or instructions.

## Models and effort

1. `harness: { id, model, effort }` wins. What it leaves out is the login, model and effort that harness has in the
   run's list, else its default.
2. `model: 'opus' | 'sonnet' | 'haiku' | 'fable'` goes by one table in the computer's settings, **Model names**. As
   shipped, each is that model on Claude Code. The user may point one at another agent, model and effort, and every script
   follows without an edit.
3. A full Claude model id runs on Claude Code. Another harness's id under `model` is refused before the run, with the
   `harness` form to use.
4. With neither, the step runs on the run's own agent.

`effort` is passed to a harness that offers that level; otherwise its default is used and the step says so.

Before a run starts, its card lists the agents it will use, and names those this computer doesn't have and what takes
their place. Where Claude Code has no login, a Claude model name means the run's own list.

There is no built-in guess such as "Opus equals this GPT": model ids of the other agents carry versions that
age, which is why `cheapest_model` has none for them either (`host/crates/agent/src/models_chain.rs`).

## When an agent can't answer

A step runs down the one [fallback chain](../../features/agent-fallback/every-place.md): the agent it named, then the
run's list (a bot's step: the bot's list). The next agent gets the prompt, what the first did, and the same folder.

- **Every agent rests**: the step waits for the one that recovers first and the run shows **Waiting for usage**. It
  doesn't fail and doesn't give `null`.
- **A step that says nothing** for `stallMs` is started again, at most 5 times, as in Claude. There is no limit on its whole time.
- **Failed for good**: `null`, or with `required` the run stops with Retry, which keeps every finished step.

`every-place.md` gets a row for one-off steps, with a test that the second agent takes over.

## Structured answers

| Harness | How |
|---|---|
| Codex | `outputSchema` of `turn/start` (in 0.179.0's protocol; Codync doesn't send it yet) |
| Claude Code | `--json-schema`, if it works with streaming input ([not verified](../workflows-v2.md#not-verified)) |
| The others | the prompt asks for JSON with the schema |

Each answer is checked in the host whatever the way, and asked again in the same session with what was wrong, up to 5
tries. A fallback agent gets the schema its own way.

## Worktrees and agent types

- `isolation: 'worktree'` uses the code of a thread's worktree, at `~/.codync/worktrees/<run id>/<step>`, from the
  commit the folder is on. One without changes is removed with its branch; one with work is kept and named in the
  run's result.
- `agentType` reads `.claude/agents/<name>.md` of the project, then the home folder's. On Claude Code it is that agent. On another harness
  its text goes before the prompt and its model by the table; when it limits tools, the step is refused there, because
  only Claude Code holds that limit.

## Chats and results

By [unified conversations](../unified-conversations.md), only the user speaks to a home chat. So:

```mermaid
flowchart LR
  U[User or bot in a chat] -->|run_workflow| R[Run]
  R --> A[One-off agent]
  R --> B[Bot, in a session of its own]
  A -->|answer| R
  B -->|answer| R
  R -->|one record, when it ends| F[Fork of the starter's chat]
  F -->|conclusion| H[Home chat]
```

- A bot's step no longer writes "Workflow · title" lines and replies into that bot's home chat. The step and all it did
  are in the run; the bot's page links to runs it worked in.
- A step's answer goes to the script and nowhere else.
- The run comes back to the chat that started it as **one record**: name, outcome, steps, time, and what the script returned. A
  fork reads it and writes the conclusion, as for a thread's report.
- `approval()` and an agent's own permission request are cards on the run, and also in the chat it was started from.
  One that waits takes no place among the steps at once.
- `output({ target: 'chat', bot })` is an explicit message, shown as from the workflow.

This is why the fifth pull request waits for 2.66.0.

## Where a run starts

| From | How |
|---|---|
| A chat | the bot's `run_workflow` with a name and `args`; a card unless this content is always allowed |
| Workflows page, terminal | Run, with a field for `args` |
| A routine | the routine names the workflow; allowing it is part of saving the routine, for that content |
| Schedule, webhook | today's triggers; for a project's file they are kept on the computer, beside the file's path |
| Another app over MCP | today's `workflows` scope and level |

A computer's list shows both homes together, each row marked **Project** (with its folder) or **This computer**. They
have one format, one runner, one run view.

## Beside Claude's own Workflow tool

The same files serve both, so there is nothing to set up twice. In a bot on Claude Code, the bots' guide says: use
`run_workflow` when a step names a harness or bot, when it must outlive the chat, or when the user should follow it on
the phone. A run Claude started itself stays Claude's. Its progress messages (`task_progress` with
`workflow_progress`: phases, agents, model, state) already reach the host, which keeps only their description today; the
run view can draw them read only. Whether to turn the tool off instead is
[open](../workflows-v2.md#open-for-the-maintainer).

## Safety

A script from a repository is a stranger's program that starts agents with the user's rights.

- **Nothing runs unseen.** Opening a project only lists names. The first run of some content shows a card: where the
  file is, its phases, which agents and bots it names, whether it asks for more than one can see (a computed name). **Allow once**, **Always allow this
  version**, **Don't run**. The card is needed in every permission mode.
- **The hash covers what runs.** The host reads the file once, hashes and freezes it for the run. A script it calls with `workflow()` has
  a hash and a yes of its own.
- **Bots only as allowed.** A named bot is reached when the access rules let the starter reach it, at the lower of both
  levels. A name that is computed and wasn't on the card asks when it comes up.
- **Never looser.** A step's mode is the starter's or stricter. Codync answers no permission request for an agent and
  rewrites none: they are cards.
- **Text is data.** `args` from a trigger and other steps' answers are marked as such in a bot's step, as today.
- **The script itself can do nothing** but call these hooks: no files, network, processes or clock. It stays in its own
  process with a memory and time limit.
- **Folder trust stays the agent's.** Allowing a script doesn't [trust its folder](../../features/folder-trust.md).
- A bot may save a script to its computer's list with a card, as today, and may write one into a project like any
  file: it asks at its first run.

## What the user sees

| | Shows | Can do |
|---|---|---|
| Desktop | the canvas for a script it can draw; else the script beside the run view | edit, run, stop, retry, copy a project's |
| Terminal | the outline or the script; runs as a list by phase | the same |
| iPhone, Android | runs as a list by phase, each agent with its harness, state and time | approve; run, stop and retry, if [so decided](../workflows-v2.md#open-for-the-maintainer) |

The run view draws **what happened**, not the code: phases in order, under each its steps with label, who did it,
state and time; a step opens to its transcript. Loops and branches need no picture, since only the steps that ran show.
Steps past 50 in a phase fold into a count by state.
