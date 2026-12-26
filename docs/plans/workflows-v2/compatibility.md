---
description: Read to see which parts of a Claude Code workflow script Codync will run as they are, differently or not at all. Proposed.
---

# Claude's workflow scripts in Codync, item by item

Part of [workflows, version 2](../workflows-v2.md). Proposed; the *Today* column is what the code does now.

Sources for Claude's side: [its documentation](https://code.claude.com/docs/en/workflows) (read 2026-12-26), the
Workflow tool's own description in 2.1.358, and [a run on a mock API](#checked-on-the-real-claude-code). The
documentation shows only part of `agent()`'s options and promises no stable format, so the
[conformance suite](../workflows-v2.md#checks) is what keeps this page true.

## Contents

- [The table](#the-table)
- [What Codync adds](#what-codync-adds)
- [Our three scripts, today](#our-three-scripts-today)
- [Checked on the real Claude Code](#checked-on-the-real-claude-code)
- [Converting what is stored](#converting-what-is-stored)

## The table

| Item | Today | Version 2 |
|---|---|---|
| Top-level script with `await` and `return` | refused | as is |
| `meta`: `whenToUse`, phases with `detail`, `model` | refused | as is; `model` in a phase is only shown |
| `agent(prompt, opts)` | the first argument is a bot id | as is |
| `label`, `phase` | `phase` ignored | as is |
| `schema` | a small subset | full JSON Schema, checked by a library; up to 5 tries, as Claude |
| `model`, `effort` | ignored | [as is on Claude Code](steps.md#models-and-effort); elsewhere by the table |
| `isolation: 'worktree'` | ignored | as is, with a thread's worktree |
| `isolation: 'remote'` | ignored | refused: a step runs on this computer |
| `agentType` | ignored | as is on Claude Code; elsewhere its text goes before the prompt |
| Options that narrow (`disallowedTools`, `bashCommandClamp`) | ignored | held, or the step is refused on a harness that can't hold them. Never dropped quietly |
| `stallMs` | ignored | as is |
| Other options | ignored | ignored, with a note on the run |
| `null` for a failed or skipped step | the run fails | as is |
| `parallel` | 64 at most, a failure ends the run | as is, 4,096 at most |
| `pipeline` | **waits for all items after each stage**; stages get `(value, index)` | streams; stages get `(prev, item, index)` |
| `phase`, `log` | the same | as is |
| `args` | `args.input`, a string | as is, any JSON value. A trigger's text comes as a string |
| `budget` | refused | as is; `total` is the run's own setting, else `null` |
| `workflow(name, args)` | refused | as is, one level: the project's files first, then this computer's workflows |
| `workflow({ scriptPath })` | refused | only a file inside the project's `.claude/workflows/` |
| `RegExp`, `Set`, `Map`, `console` | refused | as is; the time limit per slice stops a runaway expression |
| `setTimeout`, `clearTimeout` | refused | as is, [kept over a restart](runner.md#timers) |
| `Date.now()`, `Math.random()`, `new Date()` | refused | throw, as in Claude |
| `import`, files, network, Node | refused | refused, as in Claude |
| Script size | 65,536 bytes | 524,288 characters, what Claude's tool takes |
| Steps in a run | 100 | 1,000 |
| Resume after an edit | none | as is: the unchanged first part is reused |
| `~/.claude/workflows/`, plugins' `workflows/` | not read | the home folder's as is; a plugin's not: Codync doesn't load Claude's plugins |
| `/name args` in a chat | not there | a bot runs it by name with `run_workflow`; no new slash command |

**A script that asks for something Codync refuses is stopped before its first step**, with the item and its line, where
the parser can see it.

## What Codync adds

| Addition | Meaning | In Claude Code |
|---|---|---|
| `harness: 'codex'` or `{ id, model, effort }` | the agent for this step | ignored; `model` and `effort` beside it still count there |
| `bot: 'code-reviewer'` | one of this computer's bots, by its address name or id | ignored |
| `required: true` | a failure stops the run, with Retry | ignored: the step gives `null` |
| `approval(question)` | waits for the user; a no ends the run | doesn't exist |
| `output({ target, text, bot })` | a notification or a message | doesn't exist |

A script meant for both guards the hooks: `if (typeof approval === 'function') await approval('Ship it?')`.

`bot` and `harness` together are refused: a bot has its own agent.

## Our three scripts, today

`.claude/workflows/`, none of which can be saved now:

| Script | Size | Refused for | Needs |
|---|---|---|---|
| `after-code-change.js` | 82 KB | size, top-level code, `whenToUse`, `detail`, prompt first, `setTimeout` | the third and fourth pull requests |
| `release-pr.js` | 29 KB | top-level code, regular expressions, `whenToUse`, prompt first, `workflow()` | and the seventh |
| `review-issue-pr.js` | 83 KB | size, top-level code, regular expressions, `Set`, `Map`, `workflow()` | and the seventh |

Two more limits of today would stop them later: a step ends after an hour, while a release's gate may take
7, and one open run per workflow, while changes in several worktrees finish side by side.

All three were run **unmodified** in the engine Codync already uses (boa 0.21.1) and in Node, with made-up answers and
six different orders of answering: all 18 traces were the same in both, and after the first, no slice
took a millisecond ([the experiment](runner.md#what-was-measured)). The made-up answers end each script early, so the deep
paths were not reached.

## Checked on the real Claude Code

2.1.358, headless, with a local stand-in for the API and no account. A probe script gave:

- `agent('…', { harness: 'codex', bot: 'reviewer' })` ran as an ordinary step. **Unknown options are ignored.**
- `model: 'gpt-5-codex'` was sent to the API as it is, with a warning in the log. A real API would refuse it, which is
  why `harness` holds its own model.
- `typeof` gave `undefined` for `approval` and `output`, `function` for `setTimeout` and `Set`, `object` for `console`.
- `pipeline` stages got `(prev, item, index)`; `parallel` gave `[null, 5]` for a throw beside a 5, and
  the run told its session about the throw.
- `args` is `undefined` when none are given.

## Converting what is stored

One schema step, for workflows, their 50 versions and the copy a waiting run holds:

- `agent("id", text, opts)` → `agent(text, { ...opts, bot: "id", required: true })`; `botId` in `output` → `bot`; `export default async function
  ({ … }) { body }` → `body`; a pipeline stage's second parameter moves to third place. The parser gives each call's
  position, so the text around it, comments too, stays.
- A canvas workflow has no script of its own to convert: the canvas writes the new form.
- A script the step can't convert with certainty (`agent` under another name, a bot id that is computed) is kept as it
  is and **paused**, with the reason and the line, on every client. It is never guessed at.
- An open run of the old form ends as interrupted, with Retry.

The old form is then refused with a message that shows the new one, and its code is deleted.
