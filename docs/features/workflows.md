---
description: Read before you change workflows, their script, triggers or webhooks, or who may save one.
---

# Workflows

A workflow belongs to one computer. It is a graph of triggers, prompts, agents, conditions, approvals and outputs, and the same workflow is a script. The desktop app draws and edits the graph. The terminal UI edits the same graph as a step list when the shape is an outline, and edits settings only when it is not. The iPhone and Android apps can start a manual run, stop a running or waiting run, retry a failed step and answer approvals. Editing the definition stays on the computer. A notification with a `runId` opens that run on the phone, one with only a `stepId` opens that standalone step, else the workflow's detail. The host (`host/src/workflows/`) saves the graph, validates it, runs it, and owns schedules and webhooks.

Routines stay per bot (`host/src/routines/`). A workflow can call more than one bot on this computer in one run. The two are not merged and nothing is migrated between them.

The implementation spec is [the design](../design/workflows.md). A script the canvas can draw runs as the graph. Anything else (parallel, pipeline, loops, phases) runs in a dedicated child that keeps the script alive between steps. A bot can read and rewrite only the workflows it created. Saving or running one waits for the user to allow it. A save changes the next run.

## Contents

- [What a run does](#what-a-run-does)
- [Where a definition lives](#where-a-definition-lives)
- [Who can change a script](#who-can-change-a-script)
- [Saving](#saving)
- [Events](#events)
- [Webhooks](#webhooks)
- [Next](#next)

## What a run does

Manual and bot-initiated dynamic script runs may overlap. Schedules skip and webhooks return busy while any run is open. Each uses its own snapshot, arguments, approvals and timers. A graph has at most one open run. Starting another returns `A run is already in progress`. A manual run of a graph that has steps and no trigger starts from the steps with no incoming line. A blank canvas, a script, or a schedule or webhook without a trigger returns `Add a trigger first`.

A timer callback that throws or rejects fails its run. When the script returns, its remaining timers are skipped.
A failed optional call resolves to `null`. Start a new run to try that call again, because later steps may have used that value.

A manual run is allowed while the workflow is paused. A schedule or webhook does not start a paused workflow. Pausing does not cancel the run that is already going, and it does not bump the graph revision.

After step 50 in a named phase the host folds finished rows by status, keeping failures and approvals visible. Clients show duration when both timestamps are known.

The four clients show a phase heading when the phase changes and an arrow between successive agent names. Run and step details use the script label as the title when supplied. They include the phase and an ordered list of up to 64 executor display names (`agents`). The host appends a name after dispatch, skipping consecutive duplicates. Older runs have an empty list when no such record exists.

An agent step is a turn on that bot, in its own session slot `workflow-{stepId}`, with a separate transcript. The paired client can page it with `workflowStepEntries` (stepId and optional before sequence, 50 entries). Its response includes a plain text page and a before cursor for the next older page. The terminal shows the most recent page when the user expands an agent step. Tool calls, thoughts and answers stay with the step even when a one-off actor is removed. Deleting the step removes its transcript. Questions, permissions, sign-in and folder trust cards reach the named bot’s chat. Late writes after step deletion are ignored. The bot's reply is the step's output. A step whose agent can't start, neither the bot's own nor the next in its list, fails with the reason, and the bot goes on with what waited behind it. Incoming trigger text is labeled as untrusted event content, not a new instruction. When the workflow was created by a different bot, the prompt says so. A step that repeats more than 20 times fails with `This step repeated too many times`.

An approval step waits until someone accepts or rejects it. Rejecting stops the run. An output step either posts a notice into a bot's chat or sends a done notification. The notification's `userInfo` carries the workflow, run and step ids.

The local user can inspect a script without saving or evaluating it. `previewWorkflowExecution` takes `script` and an optional starter bot id (`starter`). It lists literal agent requests in source order, including branches that may never run. A named bot uses its own chain. A one-off request specifies a harness, a Claude model name, or neither (the starter's chain). A missing bot or unlisted model gives the step a problem. Catalog checks use the last local model list without starting an agent. Preview does not grant permission to run.

`workflowModelNames` reads this computer's mapping of opus, sonnet, haiku and fable. `setWorkflowModelNames` replaces local overrides with `modelNames`, keyed by those names, each with a harness id and optional model and effort. Omitted keys return to Claude Code. The file never receives a login or command.

For `agent(prompt)` with no bot, the local user chooses a starter with `setWorkflowStarter` (`id`, `baseRevision`, `starter`). The binding checks the workflow revision, file location and starter settings before a manual, scheduled or webhook run. A bot-created workflow only accepts its own bot. A removed login profile blocks the step. When Claude is known to be signed out, a Claude model hint uses the starter's chain. A specific harness still requires its login. One-off sessions only use installed candidates, including on fallback. A run keeps the local mappings it started with. A missing starter or changed permissions block dispatch and stop active workers on the next one-second sweep. The script editor requires a named bot until it can bind a starter. Each invocation gets a private actor and session with the starter's folder, sandbox, enabled connectors (including Composio) and fallback chain. The worker receives no Codync profile, memory or chat history. Its temporary actor is removed when the step ends.

Preview and binding accept local `overrides.workflow` and `overrides.steps` (by unique literal label). A step choice takes precedence over a workflow choice, then the script and computer mappings, then the starter. Named bots keep their own chain. With missing or duplicate labels, review the choices before applying a step exception. No override is written into the script.

The computer admits six agent steps at once by default. Local `workflowSettings` reads `stepsAtOnce`, and `setWorkflowStepsAtOnce` accepts an integer from 1 through 16. The host rebuilds the queue from running steps on restart. Runs take turns, skipping busy workflow actors. Approval steps and timers use no place. An agent waiting for a permission card can let another agent start. Lowering the limit leaves work in progress alone. This setting is independent of a bot's thread limit.

With a JSON Schema, the first prompt and every retry describe the required JSON. For closed objects up to 8 KiB with every field required, the host also passes a conservative subset to the native adapter. It accepts plain strings, numbers, integers, booleans, arrays and closed objects, up to 100 properties and five levels below the root. Other schemas use prompt instructions and local validation. Codex receives `outputSchema` for that turn only (app-server 0.167.0). Claude Code receives `--json-schema` when the step opens or reopens its session, except through batch launchers. Exhausted structured retries count as a missing answer for the host validator. In a local test Claude Code 2.1.354 accepted streaming JSON input and returned `structured_output` alongside the text result. The host uses the structured value when present, checks every answer locally and requests a correction up to four times. A fallback gets the same constraints through its own adapter.

Each script run keeps one `codync-host workflow-script` child. The parent allows two seconds per slice of JavaScript. Time waiting for people and agents is separate. After ten idle minutes the host releases the child. On the next answer, or on restart, it reconstructs the script from recorded calls and results in settlement order. A mismatch stops the run. The child caps its address space, and Boa limits recursion and stack depth. Each pipeline item advances independently. Results retain input order. An agent failure gives `null` unless the call specifies `required: true`. The slice deadline applies to loops and regular expressions too. The host's `match()` is the linear matcher. The replay does not hold the workflow gate.

### Claude Code native runs

Claude Code keeps control of its own Workflow tool. For native Claude sessions the host records observed
background workflow starts, phase and agent updates, and ends separately from runnable definitions.
The four clients opt in to the latest 50 observations with `workflows({includeNative: true})`. Only the list and `workflowRun` understand the `claude:` prefix. Opening a row goes directly to the observed run, with no editing or execution controls. An interrupted observation says Interrupted.
`workflowNativeRuns` pages 50 summaries using the previous page’s last sequence as `before`.
`workflowNativeRun` takes a run id. These records have no run, retry, permission or stop operation.
Only reported properties are shown. The adapter discards prompt and output previews. Each update retains
up to 256 phase and agent changes, with up to 2,048 entries per run. A missing end after restart is marked lost.
Deleting the bot removes its observations.

### Nested workflows

Use `workflow("review", args)` or a literal `workflow({scriptPath: ".claude/workflows/review.js"}, args)`.
Resolve project files first and local titles second. A path never falls back. Resolve at most 16 distinct calls, one
level deep. Require unambiguous, enabled, approved scripts accessible to the starter. Bind the selected files, their
revisions and branches to the starter. A changed dependency requires another review before running.
The parent supplies its settings, budget and journal. Keep the child's arguments scoped to the call.
The host stores the resolved sources in the private run snapshot so restart uses the original code.
Agent options may use a literal model constant and one literal options spread, including two conditional choices.
Declare bot, agent type and permission options directly. The host verifies dispatched agents against those choices.

### Project scripts

The local client lists plain JavaScript files in registered projects with `workflowProjectFiles`.
A file at `.claude/workflows/<name>.js` stays read-only. The name accepts ASCII letters, digits, dashes,
underscores and internal dots. A link cannot supply the directory or the script.
`previewProjectWorkflow` takes a project root and filename. Pass both and the returned digest to
`approveProjectWorkflow` to pin that file in the computer list. Discovery never runs or approves a script.
An approved reference has its own id, history, starter and local triggers. Removing it leaves the checkout alone.
External edits block all new runs until the usual file review approves the new bytes.
The host reports only the outcome of project reviews in `workflow_project_reviewed`.

### Agent definitions and tool restrictions

One-off steps can choose a literal `agentType`. Read the linked or default project's
`.claude/agents/<name>.md` before the home folder's. Only plain files up to 16 KiB are accepted.
A run pins up to 16 definitions, including the prompt and YAML name, description, model, tools and disallowedTools.
The starter approval covers their digest. Edits block new runs until the starter is approved again.
Explicit model choices override a definition's model. An inherited model uses the starter.
Claude Code receives a named definition and the intersection of tool lists. The approved prompt travels in the appended system prompt file, outside the command line. An explicit `tools` list permits built-ins only. The host removes session MCP servers and disables Claude Code server discovery for that step. Step denials extend existing denials.
Other adapters receive the text before the step prompt and refuse restricted steps, including on fallback.
Reject unsupported frontmatter, nonliteral options, tool patterns and `bashCommandClamp` before execution.

### Isolated agent steps

`agent(prompt, { isolation: "worktree" })` checks out the current commit of the linked project or the starter’s default Git project.
A linked project must belong to the starter. A named bot keeps its own workspace, so the two options cannot be combined.
The host reserves the agent slot before Git starts. It rechecks the starter before dispatch and uses the source project for folder trust.
The thread worktree code creates `worktrees/<run-id>/<step-id>` in the computer data folder.
An interrupted checkout is reclaimed only when its location, Git registration and branch match that step. The orphan sweep skips reserved and active steps.
After the worker exits, remove clean checkouts and their branches. Keep unmerged commits or changes in place.
`workflowRun` lists the checkout path, branch and step in `run.worktrees`. The run view prefixes the step output with the kept branch and path without changing the script result. A result returning to chat waits for that decision.

### Script token budgets

Pass a positive integer `budget` (at most 10¹²) to `startWorkflowRun` or `run_workflow`.
Only workflows with script execution accept a budget. A drawable script uses graph execution and the host rejects its budget before asking for approval. The host saves an accepted limit with the run. A retry keeps the previous charge in settlement order while its replacement waits. Copilot session totals contribute only the new tokens since the previous report. Without a limit, `budget.total` is null and `budget.remaining()` is Infinity.
`budget.spent()` increases as agent steps settle in journal order, including all attempts at a schema correction.
At or above the limit, the next `agent()` throws. Parallel calls already started can finish above it.
A missing usage report counts as zero and sets `run.budget.incomplete`. Context occupancy never counts.
The run detail returns the limit as `total` and reported tokens as `spent`.

## Where a definition lives

By default the computer keeps one editable file per workflow at `workflows/<id>.js` in its data folder. The id survives a rename.
A `// @codync-canvas` line holds the layout, triggers, edges and fields the script alone cannot recover. The rest is
the JavaScript shown in the editor. The owner id limits access through tools. It never chooses the folder.

The desktop on that computer can move the file into a registered project at `.codync/workflows/<id>.js`
or back. Only a local client can call `workflowProjects` and `moveWorkflowFile`. A move checks the revision and
approved digest, creates the destination without replacing a file, verifies both copies and removes the source.
A private transfer record survives a crash until the new location and revision commit together. Moving pauses
automatic triggers. Bot permissions, versions, secrets and runs stay on the computer. No Git command runs.
The phone, remote desktop and terminal list the location without offering the local desktop's file operation.

The serving host upgrades older databases at takeover (schema 27). It records a private version, writes the file without
overwriting a different one, reads the file back and compares both graph and script before clearing the old definition.
Unresolved exports stay paused with their original data and retry at takeover. Move a conflicting file aside first.
A missing creator keeps its original tool restrictions. An already migrated file that disappears is never regenerated.

Schema 28 converts the [script format](../design/workflow-script-format.md) at takeover. Older open runs are marked failed and need a manual retry. A script that can't be converted stays intact and paused, with the reason in `fileProblem`. Review and save a valid script before enabling it.

SQLite keeps the file digest, permissions, revision, trigger state, bot references, secrets, versions and execution
snapshots. During a save, a pending marker and the prior file cover the gap between publishing the new bytes and committing
their digest. A restart or read settles an interrupted write. Keep the data directory together when backing it up.

A changed file blocks new runs, including webhooks and schedules. The local user's `previewWorkflowFile` checks the
script and shows its graph, digest and revision. `approveWorkflowFile` takes that digest and `baseRevision`, checks
both again and saves the reviewed script with fresh canvas metadata. The apps have no review control yet. Neither method is a bot tool. Existing runs use
their own snapshots.

## Who can change a script

A workflow a person creates has no owner bot. The workflows tools do not list, read, save or run it. A workflow a bot creates stores that bot as `owner_bot_id` and starts enabled, on the `triggers` the bot gave it, or only by hand when it gave none. `list_workflows` and `read_workflow` return that bot's workflows only. For the bot's own workflows, `save_workflow` (including creation) and `run_workflow` use `Gate::Own`. If the caller's current mode asks nothing and no network ceiling holds it, the host records the approval in chat after success. When the save supplies triggers, the notice lists their descriptions, including schedule times and webhook labels, without copying the script or webhook credentials. Other modes and a ceiling require a card. The chat beside the canvas always requires a card because it can reach other bots. The local starter binding and any explicit approval step still apply. The card is a stored action (`host/src/actions/`): it outlives a host restart, a save checks its `baseRevision` when it runs, and a run's request key, made before the card, keeps one approval from starting two runs. A named agent step in a bot-saved script can use only that bot. A one-off agent can use only that same bot as its local starter. Starting a script step checks the bot id again, so `const run = agent; await run("other-bot", ...)` does not start the other bot. Another bot's workflow is reached with `send_message` to `bot:<id>`, which asks that bot to use its own `run_workflow`.

A run a chat starts with `run_workflow` pins the revision and file path before checking the gate. The host saves that chat and title with the run. A conversation fork reads the terminal result at Ask and can send a conclusion to the starting chat. If it sends none, the host delivers the original result. The record key belongs to the run. Delivery waits for conversation restoration on restart. For a graph run, the snapshot pins the agent nodes named by the script's return, so an unrelated later step cannot replace the answer. A client starting a run directly cannot choose a destination chat. Inputs and intermediate answers stay out of the result unless the script returns them explicitly.

A chat-launched run also shows its approval steps in the starting chat. The card id includes the step attempt id. A chat press and `decideWorkflowStep` both decide that same step under the workflow lock. The host reconciles unanswered cards with step status after restart. Agent permission requests follow the starting chat too, with the executing actor retained for routing the answer. If the starting chat was deleted, permission requests stay with the executor. Choices, notices and files always stay with the executor. Runs without a starting chat continue to use the run view for approval steps.

## Saving

`saveWorkflowGraph` is compare-and-swap on `baseRevision`. A conflict is a successful response (`ok: false`, `conflict: true`) whose `workflow` is the current detail. The editor replaces its graph from that and drops the unsaved edit.

The host keeps the last 50 versions. The first save of a revision is a version; another save within five minutes does not add one.

Deleting a workflow leaves an externally modified file alone. Otherwise it removes the approved file and deletes its nodes, edges, versions, triggers, secrets, receipts, runs and steps explicitly. SQLite foreign keys are off.

Deleting a bot pauses workflows it owns or that name it in the node index and bumps their revisions. The file and original access restrictions stay in place. Choose another executor before resuming.

## Events

Changes go out as a live `workflow` event (`graph`, `enabled`, `run`, `step`, `deleted`). They are not in the catch-up list and they have no `rev`. Clients that do not know the type ignore it. `hello.workflows` is `true`. Missing that field means the computer is too old to show the entry. This does not raise `minApp`.

## Webhooks

A workflow webhook is one more row in the hook list the computer already publishes to the cloud (`{"t":"hooks"}`). The public URL stays `POST /v1/hooks/{computerId}/{hookId}`. On the computer the path is `POST /hooks/workflows/{hookId}`. A private relay does not serve public webhooks. The host publishes routine and workflow hooks together after a complete read, including an empty set. A deferred read retries on the next change or heartbeat. When a workflow key lookup fails, the relay retries delivery and the local endpoint returns HTTP 503.

The signature is checked before the workflow gate, and before a paused workflow is distinguished from an unknown one. An unknown hook and a bad signature are both unauthorized. A GitHub `ping` does not start a run. The run stores the parsed event, and the agent sees it as untrusted trigger data. A delivery id is remembered. A body with no delivery id is not stored as a permanent receipt, so the same body can run again.

## Next

Still to walk on the real apps: desktop create, connect, run and history; on the iPhone simulator and, where the SDK is installed, the Android emulator, the list, a workflow, a run and an approval. Still out of this version: a phone canvas, a model node, image nodes, message triggers, output beyond a notification or a chat, a condition that asks a bot, and a script that calls another workflow. Details are in the design.
