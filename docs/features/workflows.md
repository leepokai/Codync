---
description: Read before you change workflows, their script, triggers or webhooks, or who may save one.
---

# Workflows

A workflow belongs to one computer. It is a graph of triggers, prompts, agents, conditions, approvals and outputs, and the same workflow is a script. The desktop app draws and edits the graph. The terminal UI edits the same graph as a step list when the shape is an outline, and edits settings only when it is not. The iPhone and Android apps can start a manual run, stop a running or waiting run, retry a failed step and answer approvals. Editing the definition stays on the computer. A notification with a `runId` opens that run on the phone, one with only a `stepId` opens that standalone step, else the workflow's detail. The host (`host/src/workflows/`) saves the graph, checks permissions, executes actions and owns schedules and webhooks. `codync-workflow` validates graphs, plans steps and converts scripts to and from canvases using the host’s harness catalog. See [Rust crate boundaries](../architecture/rust-crates.md).

Routines stay per bot (`host/src/routines/`). A workflow can call more than one bot on this computer in one run. The two are not merged and nothing is migrated between them.

The implementation spec is [the design](../design/workflows.md). A script the canvas can draw runs as the graph. Anything else (parallel, pipeline, loops, phases) runs in a dedicated child that keeps the script alive between steps. A bot can read and rewrite only the workflows it created. Local bots and ordinary local tasks can run any workflow here under their usual approval settings. A save changes the next run.

## Contents

- [What a run does](#what-a-run-does)
- [Where a definition lives](#where-a-definition-lives)
- [Who can change a script](#who-can-change-a-script)
- [Saving](#saving)
- [Events](#events)
- [Webhooks](#webhooks)

## What a run does

Manual and bot-initiated dynamic script runs may overlap. Schedules skip and webhooks return busy while any run is open. Each uses its own snapshot, arguments, approvals and timers. A graph has at most one open run. Starting another returns `A run is already in progress`. A manual run of a graph that has steps and no trigger starts from the steps with no incoming line. A blank canvas, a script, or a schedule or webhook without a trigger returns `Add a trigger first`.

A timer callback that throws or rejects fails its run. When the script returns, its remaining timers are skipped.
A failed optional call resolves to `null`. Start a new run to try that call again, because later steps may have used that value.

A manual run is allowed while the workflow is paused. A schedule or webhook does not start a paused workflow. Pausing does not cancel the run that is already going, and it does not bump the graph revision.

After step 50 in a named phase the host folds finished rows by status, keeping failures and approvals visible. Clients show duration when both timestamps are known.

The host sets `canRetry` on the latest attempt of each failed step in a failed or stopped run. A graph must have no open run. A script excludes optional calls, superseded attempts and agents that have spent the run’s token budget. A failed standalone step can be retried on the desktop canvas when no run is open. Retrying a step in a run keeps the original attempt in its history.

The four clients show a phase heading when the phase changes and an arrow between successive agent names. Run and step details use the script label as the title when supplied. They include the phase and an ordered list of up to 64 executor display names (`agents`). The host appends a name after dispatch, skipping consecutive duplicates. Older runs have an empty list when no such record exists.

The desktop canvas lists calls without matching nodes in a collapsible run panel. Each row keeps its title, available duration and agent identity. A check marks completion. Open a row with a chevron for Activity. Approval and retry use separate controls. See [icon rules](../design/icon-first.md).

An agent step is a turn on that bot, in its own session slot `workflow-{stepId}`, with a separate transcript. The paired client can page it with `workflowStepEntries` (stepId and optional before sequence, 50 entries). Its response includes a plain text page and a before cursor for the next older page. Only steps marked `supportsActivity` offer the reader, so older hosts and native observations show no activity control. The open latest page refreshes every three seconds while the step runs. The terminal shows just that page under the step’s output or error. Tool calls, thoughts and answers stay with the step even when a one-off actor is removed. Deleting the step removes its transcript. Questions, permissions, sign-in and folder trust cards reach the named bot’s chat. Late writes after step deletion are ignored. The bot's reply is the step's output. A step whose agent can't start, neither the bot's own nor the next in its list, fails with the reason, and the bot goes on with what waited behind it. Incoming trigger text is labeled as untrusted event content, not a new instruction. When the workflow was created by a different bot, the prompt says so. A step that repeats more than 20 times fails with `This step repeated too many times`.

An approval step waits until someone accepts or rejects it. Rejecting stops the run. An output step either posts a notice into a bot's chat or sends a done notification. The notification's `userInfo` carries the workflow, run and step ids.

For a dynamic script, workflow detail may include a read-only `preview` alongside the saved `graph`. It contains copies of triggers, inferred calls and branches. Node fields `previewKind`, `label` and `sourceLine` describe the call site (one-based, when known). A runtime marker means the host cannot determine the steps statically, for example in a loop. The parser uses bounded traversal without evaluating JavaScript. Invalid source has no preview. Desktop uses the existing canvas in read-only mode and links to the matching script revision. Phones and the terminal use the preview for detail rows only. Never save the preview or pass it to the runner.

The desktop Script dialog keeps the opened revision and its own draft until a successful save or cancellation. Errors and conflicts leave the editor open. CodeMirror shows logical lines and indents continuations visually. Cancel discards the draft. A newer revision cannot be overwritten by a draft opened against an older one.

The local user can inspect a script without saving or evaluating it. `previewWorkflowExecution` takes `script` and an optional starter bot id (`starter`). It lists literal agent requests in source order, including branches that may never run. A named bot uses its own chain. A one-off request specifies a harness, a Claude model name, or neither (the starter's chain). A missing bot or unlisted model gives the step a problem. Catalog checks use the last local model list without starting an agent. Preview does not grant permission to run.

`workflowModelNames` reads this computer's mapping of opus, sonnet, haiku and fable. `setWorkflowModelNames` replaces local overrides with `modelNames`, keyed by those names, each with a harness id and optional model and effort. Omitted keys return to Claude Code. The file never receives a login or command.

For `agent(prompt)` with no bot, the local user chooses a starter with `setWorkflowStarter` (`id`, `baseRevision`, `starter`). The binding checks the workflow revision, file location and starter settings before a manual, scheduled or webhook run. A bot-created workflow only accepts its own bot. A removed login profile blocks the step. When Claude is known to be signed out, a Claude model hint uses the starter's chain. A specific harness still requires its login. One-off sessions only use installed candidates, including on fallback. A run keeps the local mappings it started with. A missing starter or changed permissions block dispatch and stop active workers on the next one-second sweep. The editor can save a one-off step before the user chooses a starter at run review. Each invocation gets a private actor and session with the starter's folder, sandbox, enabled connectors (including Composio) and fallback chain. The worker receives no Codync profile, memory or chat history. Its temporary actor is removed when the step ends.

Preview and binding accept local `overrides.workflow` and `overrides.steps` (by unique literal label). A step choice takes precedence over a workflow choice, then the script and computer mappings, then the starter. Named bots keep their own chain. With missing or duplicate labels, review the choices before applying a step exception. No override is written into the script.

The computer admits six agent steps at once by default. Local `workflowSettings` reads `stepsAtOnce`, and `setWorkflowStepsAtOnce` accepts an integer from 1 through 16. The host rebuilds the queue from running steps on restart. Runs take turns, skipping busy workflow actors. Approval steps and timers use no place. An agent waiting for a permission card can let another agent start. Lowering the limit leaves work in progress alone. This setting is independent of a bot's thread limit.

With a JSON Schema, the first prompt and every retry describe the required JSON. For closed objects up to 8 KiB with every field required, the host also passes a conservative subset to the native adapter. It accepts plain strings, numbers, integers, booleans, arrays and closed objects, up to 100 properties and five levels below the root. Other schemas use prompt instructions and local validation. Codex receives `outputSchema` for that turn only (app-server 0.167.0). Claude Code receives `--json-schema` when the step opens or reopens its session, except through batch launchers. Exhausted structured retries count as a missing answer for the host validator. In a local test Claude Code 2.1.354 accepted streaming JSON input and returned `structured_output` alongside the text result. The host uses the structured value when present, checks every answer locally and requests a correction up to four times. A fallback gets the same constraints through its own adapter.

Each script run keeps one `codync-host workflow-script` child. The parent allows two seconds per slice of JavaScript. Time waiting for people and agents is separate. After ten idle minutes the host releases the child. On the next answer, or on restart, it reconstructs the script from recorded calls and results in settlement order. A mismatch stops the run. The child caps its address space, and Boa limits recursion and stack depth. Each pipeline item advances independently. Results retain input order. An agent failure gives `null` unless the call specifies `required: true`. The slice deadline applies to loops and regular expressions too. The host's `match()` is the linear matcher. The replay does not hold the workflow gate.

See [workflow execution](workflows/execution.md) for the local approval flow, native observations, project sources, isolation and budgets.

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

A workflow a person creates has no owner bot. A workflow a bot creates stores that bot as `owner_bot_id` and starts enabled, on the `triggers` the bot gave it, or only by hand when it gave none. `read_workflow` returns that bot's workflows only. Only the creator can use the ordinary chat tools to replace a script. Both saves and runs use the caller's usual `Gate::Own`. If the caller's current mode asks nothing and no network ceiling holds it, the host records the approval in chat after success. When the save supplies triggers, the notice lists their descriptions, including schedule times and webhook labels, without copying the script or webhook credentials. Other modes and a ceiling require a card. The chat beside the canvas always requires a card because it can reach other bots. The local starter binding and any explicit approval step still apply. The card is a stored action (`host/src/actions/`): it outlives a host restart, a save checks its `baseRevision` when it runs, and a run's request key, made before the card, keeps one approval from starting two runs. A named agent step in a bot-saved script can use only that bot. A one-off agent can use only that same bot as its local starter. Starting a script step checks the bot id again, so `const run = agent; await run("other-bot", ...)` does not start the other bot.

Any local bot or ordinary local task can use `list_workflows` and `run_workflow` directly on this computer. A workflow made by a person or a different bot appears as `runOnly` with its ID, title, revision, enabled state and source type. It can be linked or unlinked, in any project. The tools give no access to its script, graph, path, credentials or other runs. The current task must still match when a permission card is accepted. No extra creator approval applies. The canvas chat stays bound to its workflow. This does not grant shared access to remote tasks, groups or routines.

A run a chat starts with `run_workflow` pins the revision and file path before checking the gate. The host saves that chat and title with the run. For a shared run or a task, the host delivers the terminal result once to the caller with the run ID and step statuses. The task can end its turn and resume there. The receipt includes the total step count and the first 32 step statuses. If it exceeds 8,000 bytes, the host marks it as truncated, drops worktree details and, if necessary, returns a text preview of the final output. Deleting a workflow stops its active runs and delivers pending results before removing their records. Stopping the task detaches delivery. For a regular bot running its own workflow, a conversation fork reads the terminal result at Ask and can send a conclusion to the starting chat. If it sends none, the host delivers the original result. The record key belongs to the run. Delivery waits for conversation restoration on restart. For a graph run, the snapshot pins the agent nodes named by the script's return, so an unrelated later step cannot replace the answer. A client starting a run directly cannot choose a destination chat. Inputs and intermediate answers stay out of the result unless the script returns them explicitly.

A chat-launched run also shows its approval steps in the starting chat. The card id includes the step attempt id. A chat press and `decideWorkflowStep` both decide that same step under the workflow lock. The host reconciles unanswered cards with step status after restart. Agent permission requests follow the starting chat too, with the executing actor retained for routing the answer. If the starting chat was deleted, permission requests stay with the executor. Choices, notices and files always stay with the executor. A live agent question belongs to the active step attempt even when its chat has no turns yet. The actor matches the step ID and the pending call before accepting the answer. Runs without a starting chat continue to use the run view for approval steps.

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

Walk the list, workflow detail, runs and approvals on the iPhone simulator and on [Android in the cloud](../guides/test-stack/in-the-cloud.md).
