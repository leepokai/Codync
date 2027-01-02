---
description: Read when reviewing execution settings, project dependencies, Claude observations, restrictions or budgets.
---

# Workflow execution

## Contents

- [Reviewing a run](#reviewing-a-run)
- [Workflow list](#workflow-list)
- [Claude Code native runs](#claude-code-native-runs)
- [Nested workflows](#nested-workflows)
- [Project scripts](#project-scripts)
- [Agent definitions and tool restrictions](#agent-definitions-and-tool-restrictions)
- [Isolated agent steps](#isolated-agent-steps)
- [Script token budgets](#script-token-budgets)

## Reviewing a run

Desktop and terminal show a review before starting a script locally. Changing the starter clears the previous preview immediately. Only the response for the current selection can enable the two approval actions.

For bot-owned workflows, `starterOwner` identifies the only eligible starter even when hidden. With no available starter, the clients use the regular run request. Host preflight still enforces the saved grant for unnamed agents and nested workflows.

The local API accepts `previewWorkflowRun` for scripts with `id`, `baseRevision`, `starter` and optional `overrides`.
The host reads the approved files. The preview includes the script, branch, called workflow names and actual agent chains.
To start, repeat those fields in `startReviewedWorkflowRun` with the returned `digest`, a unique `requestId`,
the run arguments and an explicit boolean `remember`. Omitting the digest or the choice blocks the run.
The host resolves the plan again under the run lock. A change to the version, location, branch, model mapping, starter
settings, step choices, agent definitions or nested workflows invalidates that preview.
Only `remember: true` saves the binding in the same transaction that creates the run. A one-time run keeps its plan
in the run snapshot and never replaces an earlier binding. Neither method is available to paired devices.

## Workflow list

The app list includes distinct `triggerKinds` in display order (schedule, webhook, manual). A missing or empty list means manual. The list reads the trigger index without opening scripts or returning webhook secrets.

An editor can send `createWorkflow` with `blankDraft: true`, an empty graph and the fallback title Workflow. The Host picks the first free name (Workflow, Workflow 2, …) and returns `draftTicket` alongside the detail. Use that detail directly. Only on leaving an untouched canvas, send `discardWorkflowDraft` with the id and ticket. An older Host omits the ticket and keeps the file.

The Host forgets tickets on restart, a separate detail read or an update. Cleanup checks the original file digest, location, version and execution history, bindings and empty graph in one transaction. A missing or edited file stops cleanup and consumes the matching ticket, so restoring the file cannot make a repeated request succeed. Existing workflows never receive a ticket.

## Claude Code native runs

Claude Code keeps control of its own Workflow tool. For native Claude sessions the host records observed
background workflow starts, phase and agent updates, and ends separately from runnable definitions.
The four clients opt in to the latest 50 observations with `workflows({includeNative: true})`. Only the list and `workflowRun` understand the `claude:` prefix. Opening a row goes directly to the observed run, with no editing or execution controls. An interrupted observation says Interrupted. While a run is live, an agent update such as `progress` or an unfamiliar nonterminal state keeps the step running. An explicit terminal state wins. After the run ends, an unfinished step shows Interrupted.
Native rows include the original `workflowTitle`, `startedAt`, and optional `branch` and `origin`. The run detail uses the same origin. Resolve the title at read time from the thread's current task or the main bot. No available chat means no navigation target. At start the Host looks up the matching tool entry in the same chat and checks `args.dir` inside the working folder or a configured project, then the working folder. Only the local branch name is saved with the run. Missing history stays unknown. No tool arguments are copied to the run.

A reported step duration takes precedence over an explicit end time. For a non-cached completed or failed step (`done`, `completed`, `error` or `failed`) with neither, the Host estimates its end from `lastProgressAt` when it is at or after the start. A progress update alone never ends a running step. Cached results have no elapsed time.

`workflowNativeRuns` pages 50 summaries using the previous page’s last sequence as `before`.
`workflowNativeRun` takes a run id. These records have no run, retry, permission or stop operation.
Only reported properties are shown. The adapter discards prompt and output previews. Each update retains
up to 256 phase and agent changes, with up to 2,048 entries per run. After a restart, runs in a kept agent’s background list stay open by bot and task id.
Unclaimed or failed handoffs and missing processes are marked lost. Stopping a waiting thread closes its runs as stopped.
Deleting the bot removes its observations.

## Nested workflows

Use `workflow("review", args)` or a literal `workflow({scriptPath: ".claude/workflows/review.js"}, args)`.
A literal path can also select `.codync/workflows/review.js`. It never falls back to a local title.
A name first matches a registered project workflow by title or filename stem. If none matches,
an unreviewed `review.js` in either directory blocks fallback to a local workflow named `review`.
Resolve at most 16 distinct calls, one
level deep. Require unambiguous, enabled, approved scripts accessible to the starter. Bind the selected files, their
revisions and branches to the starter. A changed dependency requires another review before running.
The parent supplies its settings, budget and journal. Keep the child's arguments scoped to the call.
The host stores the resolved sources in the private run snapshot so restart uses the original code.
Agent options may use a literal model constant and one literal options spread, including two conditional choices.
Declare bot, agent type and permission options directly. The host verifies dispatched agents against those choices.

## Project scripts

Desktop and terminal offer **Files** on the local computer. Phones cannot review files.
The host returns unregistered project files and registered workflow locations once each in `reviewFiles`. Both clients hide Files before host 2.67.1 and require this field before review. A preview identifies the source path.
The host reports whether an existing file changed. The clients open unchanged versions without writing a new revision.
The preview shows the script and, when available, the graph. Approving the digest does not start a run.

The local client lists plain JavaScript files in registered projects with `workflowProjectFiles`.
Existing files in `.claude/workflows/` and `.codync/workflows/` open as read-only references.
The chooser returns a bare filename for Claude or `.codync/workflows/<name>.js` for Codync.
Pass that identifier unchanged to preview and approval. A workflow linked on this computer keeps its existing id and editing rights.
A checkout cannot enable a schedule on another computer. Only the script runs with separately approved local settings. The name accepts ASCII letters, digits, dashes,
underscores and internal dots. A link cannot supply the directory or the script.
`previewProjectWorkflow` takes a project root and filename. Pass both and the returned digest to
`approveProjectWorkflow` to pin that file in the computer list. Discovery never runs or approves a script.
An approved reference has its own id, history, starter and local triggers. Removing it leaves the checkout alone.
External edits block all new runs until the usual file review approves the new bytes.
Older content-only approvals for Claude files acquire a branch on the first matching read. On upgrade the host pins the current model mapping for older starter approvals before accepting edits or running schedules. A matching starter without a recorded branch acquires it after its first successful preflight. A later branch change requires review even with identical bytes.
The host records project review outcomes in `workflow_project_reviewed`.
For registered files, `previewWorkflowFile` and `approveWorkflowFile` report `workflow_file_reviewed` without paths, IDs or content.

## Agent definitions and tool restrictions

One-off steps can choose a literal `agentType`. Read the linked or default project's
`.claude/agents/<name>.md` before the home folder's. Only plain files up to 16 KiB are accepted.
A run pins up to 16 definitions, including the prompt and YAML name, description, model, tools and disallowedTools.
The starter approval covers their digest. Edits block new runs until the starter is approved again.
Explicit model choices override a definition's model. An inherited model uses the starter.
Claude Code receives a named definition and the intersection of tool lists. The approved prompt travels in the appended system prompt file, outside the command line. An explicit `tools` list permits built-ins only. The host removes session MCP servers and disables Claude Code server discovery for that step. Step denials extend existing denials.
Other adapters receive the text before the step prompt and refuse restricted steps, including on fallback.
Reject unsupported frontmatter, nonliteral options, tool patterns and `bashCommandClamp` before execution.

## Isolated agent steps

`agent(prompt, { isolation: "worktree" })` checks out the current commit of the linked project or the starter’s default Git project.
A linked project must belong to the starter. A named bot keeps its own workspace, so the two options cannot be combined.
The host reserves the agent slot before Git starts. It rechecks the starter before dispatch and uses the source project for folder trust.
The thread worktree code creates `worktrees/<run-id>/<step-id>` in the computer data folder.
Retrying a failed isolated step creates a new checkout for the new attempt. Any changes kept in the earlier checkout stay there.
An interrupted checkout is reclaimed only when its location, Git registration and branch match that step. The orphan sweep skips reserved and active steps.
After the worker exits, remove clean checkouts and their branches. Keep unmerged commits or changes in place.
`workflowRun` lists the checkout path, branch and step in `run.worktrees`. The run view prefixes the step output with the kept branch and path without changing the script result. A result returning to chat waits for that decision.

## Script token budgets

Pass a positive integer `budget` (at most 10¹²) to `startWorkflowRun` or `run_workflow`.
Only workflows with script execution accept a budget. A drawable script uses graph execution and the host rejects its budget before asking for approval. The host saves an accepted limit with the run. A retry keeps the previous charge in settlement order while its replacement waits. Copilot session totals contribute only the new tokens since the previous report. Without a limit, `budget.total` is null and `budget.remaining()` is Infinity.
`budget.spent()` increases as agent steps settle in journal order, including all attempts at a schema correction.
At or above the limit, the next `agent()` throws. Parallel calls already started can finish above it.
A missing usage report counts as zero and sets `run.budget.incomplete`. Context occupancy never counts.
The run detail returns the limit as `total` and reported tokens as `spent`.
