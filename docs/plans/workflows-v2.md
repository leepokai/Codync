---
description: Read before you change the workflow script format, its runner, or who does a step. Proposed, with the pull requests in order.
---

# Workflows, version 2: Claude's scripts, any agent, your bots

**Status: proposed** (2026-12-26). Nothing here is built. How workflows work today: [workflows](../features/workflows.md)
and [their design](../design/workflows.md).

A Claude Code workflow script (`.claude/workflows/*.js`) runs in Codync **unchanged**. On the same syntax, a step can
also name the harness, model and effort it runs on, or one of the user's bots. There is one format: today's
`agent("bot-id", …)` form is converted once and then gone.

## Contents

- [Why now](#why-now)
- [One script, two places](#one-script-two-places)
- [Decided in this proposal](#decided-in-this-proposal)
- [Open for the maintainer](#open-for-the-maintainer)
- [Pull requests](#pull-requests)
- [Checks](#checks)
- [Not verified](#not-verified)
- [Others, and what we take](#others-and-what-we-take)

Detail pages: [compatibility](workflows-v2/compatibility.md) (item by item, and our own three scripts),
[steps](workflows-v2/steps.md) (who does a step, models, schemas, chats, safety), [runner](workflows-v2/runner.md)
(how a script runs, restarts, limits, concurrency).

## Why now

Codync already took the idea from Claude's workflows, but in a format of its own: a bot id as the first argument, a
default export, no regular expressions, at most 100 calls, and every step a turn of a bot. None of the three scripts in
this repository can be saved in it ([why each fails](workflows-v2/compatibility.md#our-three-scripts-today)). People
write Claude's format, and so do models; a second dialect is a cost without a gain.

## One script, two places

```js
export const meta = { name: 'review', description: 'Review a change', phases: [{ title: 'Review' }, { title: 'Sum up' }] }

phase('Review')
const reviews = (await parallel([
  () => agent('Review the diff for bugs', { label: 'bugs', model: 'opus' }),
  () => agent('Review the diff for bugs', { label: 'second look', harness: { id: 'codex', effort: 'high' } }),
  () => agent('Is this in line with what we decided before?', { label: 'history', bot: 'code-reviewer' }),
])).filter(Boolean)

phase('Sum up')
return agent('Sum up:\n' + reviews.join('\n---\n'), { model: 'sonnet' })
```

| | In Codync | In Claude Code |
|---|---|---|
| `bugs` | Claude Code on Opus | the same |
| `second look` | Codex at high effort | Claude Code: it ignores `harness` |
| `history` | the bot, with its memory, instructions and own agent | Claude Code, without the bot: it ignores `bot` |

That Claude Code ignores options it doesn't know was checked on 2.1.358 with a mock API
([experiment](workflows-v2/compatibility.md#checked-on-the-real-claude-code)).

## Decided in this proposal

1. **Claude's format is the format**, stored, shown and written by the canvas. Codync adds options inside
   `agent()`'s `opts` (`harness`, `bot`, `required`) and two hooks (`approval()`, `output()`), nothing else.
2. **A step without `bot` is a one-off agent**: a fresh session that gets the prompt and the folder, no bot's memory.
   That is what Claude's own steps are. A bot is used only when it is named.
3. **`harness` holds its own model**, apart from Claude's `model`, so a script stays valid in Claude Code, which sends
   an unknown `model` to its API as it is.
4. **A failed step is `null`, as in Claude.** A step marked `required: true` stops the run instead, with Retry. The
   canvas writes it on every step and the conversion adds it to old scripts, so those behave as before.
5. **The script stays alive** in its child process for the whole run, and a journal lets a restarted host bring it back
   to the same point. Today the script runs again from the top after every step.
6. **Every step runs down the [fallback chain](../features/agent-fallback/every-place.md)**, as everything else does.
7. **A step with a bot runs in a session of its own**, never in the bot's home chat, and the run comes home as one record, by
   [unified conversations](unified-conversations.md).
8. **A project's files are used where they are.** Codync lists `.claude/workflows/` of the bots' projects and never
   copies them into its database. They are read only on the canvas, with **Copy to this computer**.
9. **A project's script needs a yes for its exact content.** "Always allow" holds for the file's hash: a changed file asks again.
   Claude remembers the name only.
10. **Several runs of one workflow at once** are allowed when a person or a bot starts them (three worktrees, three
    `after-code-change` runs). A schedule still skips and a webhook still answers `busy` while one is open.

## Open for the maintainer

| Question | Choices | Suggested |
|---|---|---|
| Claude Code's own Workflow tool inside a Codync bot | **A.** Leave it on, and show its runs in the same run view (its progress already reaches the host). **B.** Turn it off in sessions Codync starts, so every workflow is Codync's | A: the files are the same, and Codync doesn't take features out of an agent |
| What `opus`, `sonnet`… mean | **A.** Claude Code, unless a table in the computer's settings says otherwise (for example `opus` → Codex at high effort). **B.** The same table on each workflow | A: set once, and every Claude script can move to another agent without an edit |
| What the phones may do | **A.** Run, stop and retry, beside today's viewing and approving. **B.** Stay as they are | A: editing stays on the desktop and the terminal |

## Pull requests

In order. Each is complete for its users, tested and merged alone; all of them are built or none
([every change](../../AGENTS.md#every-change)). One that passes the size the repository allows is cut again
at its own seams.

| # | What it does | Why it can ship alone |
|---|---|---|
| 1 | **The format.** Parse Claude's top-level script and `agent(prompt, opts)` with `bot` and `required`; convert stored scripts and versions; the canvas, `read_workflow` and the bots' guide write the new form | Same runner, same behavior, new spelling |
| 2 | **The runner.** One live child per run, journal, restart by replay, time limit per slice | Same scripts, faster; long runs survive a restart as before |
| 3 | **Claude's semantics.** Streaming `pipeline`, `null` on failure, regular expressions, `Set`/`Map`, timers, `args`, full JSON Schema, Claude's limits, several runs at once | Scripts that were refused now run, on named bots |
| 4 | **One-off agents.** `agent()` without `bot`; `harness`, `model`, `effort`; the model table; native schemas on Claude Code and Codex; the limit of steps at once | The first pull request where Claude's scripts run from a paste |
| 5 | **Bots in sessions of their own**, and one record per run in the chat that started it. After 2.66.0 is out | Changes only where a bot's step works and where results show |
| 6 | **Worktree, `agentType`, narrowing options, `budget`** | Each was refused with its reason until here |
| 7 | **Project files.** `.claude/workflows/` listed and run in place, `workflow()`, approval by hash, routines and webhooks on them | Uses everything above; `after-code-change`, `release-pr` and `review-issue-pr` run here |
| 8 | **Run view** on desktop, terminal, iPhone and Android: phases, agents, live state; the phones' actions; Claude's own runs, if A | Reads what the host already records |

The [user manual](../../web/content/docs/workflows.mdx), the feature page and PostHog events change in each. The new
events: `workflow_step_ran` (kind, harness, whether it fell back, outcome), `workflow_script_refused` (the item it used),
`workflow_replayed` (outcome), `workflow_file_approved` (once or always). Never a script's text, name or path.

## Checks

- **A conformance suite, from the third on.** The same small scripts run in Codync's runner and in the real Claude
  Code on a mock API, in CI, and their results must match: order of a pipeline, `null`s, `args`, errors, which globals
  exist. A new Claude Code release that changes the format turns it red. No check calls a real model
  ([upstream agents](../guides/test-stack/upstream-agents.md)).
- **Our three scripts are fixtures**: they must parse, and walk to their ends on scripted answers.
- **Restart**: the host is killed at every settlement of a streaming script; the trace must equal the one of a run
  that was never cut.
- **Conversion**: every shape today's parser accepts, before and after, with the same calls.
- **Fallback**: the first agent out of usage, the second takes over, for a one-off step and a bot's.

## Not verified

- Claude Code's `--json-schema` together with the streaming input Codync uses. Its help allows it with `--print`, which
  Codync passes. If it doesn't work, Claude Code gets the same ask, check and ask again as the other agents.
- How many agents at once a computer carries well. 350 MB per forked session was
  measured for conversations; the default of 6 steps is a start, to be measured in the fourth pull request.
- Whether a model on another harness follows a prompt written for Claude. Ours name Claude's `/simplify` and subagents.
- `workflow()` with real nested scripts; the experiment only faked its answer.

## Others, and what we take

| Who | What we take | What we leave |
|---|---|---|
| [Claude Code](https://code.claude.com/docs/en/workflows) | The format, `null` on failure, streaming, a usage limit pauses instead of failing | Approval by name; a run that ends with its session |
| [Temporal](https://thenewstack.io/temporal-durable-execution-platform/), [Inngest](https://www.inngest.com/docs/learn/how-functions-are-executed), [AWS durable execution](https://docs.aws.amazon.com/durable-execution/patterns/best-practices/determinism/) | Record results, replay deterministic code | A server or service of its own |
| [agent-workflow-kit](https://github.com/moabualruz/agent-workflow-kit) | Claude's scripts on other harnesses with a table of model names | Leaving Claude Code to its own runner |
| [open-dynamic-workflows](https://github.com/Suraj1235/open-dynamic-workflows) | Nothing new | Another script format; calling providers with API keys |
