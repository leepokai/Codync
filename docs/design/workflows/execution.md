---
description: Read before changing workflow graph limits, storage, execution, approvals, retries or triggers.
---

# Workflow data and execution

## Data model

### Rust types

`NodeKind`: `trigger`, `prompt`, `agent`, `condition`, `approval`, `output`, `text`, `note`, `shape`. The first six run. The last three are annotations, plus ink strokes on the graph.

`TriggerKind`: `manual`, `schedule`, `webhook`. `Branch`: `yes`, `no`. `PortType` is `text` only. `RunSource`: `manual`, `schedule`, `webhook`. `RunStatus` and `StepStatus` are enums, not free strings.

A node has `id`, `kind`, `at`, `fields`, and optional schedule, size and style. Fields are a string map. The agent field `botId` is a bot on this computer. `task` is the instruction. A condition has `op` and `value`. An output has `target` (`notify` or `chat`) and, for chat, `botId`.

### Limits

`host/crates/workflow/src/limits.rs` caps a graph at 200 nodes, 400 edges, 500 strokes and 1 MiB of JSON. It allows 32,000 input characters, 20 passes, 524,288 script characters, 1,000 script calls and 4,096 parallel items. The host sets the remaining limits in `host/src/workflows/limits.rs`, including 2,000 steps per run, 50 versions, a version gap of five minutes and a step timeout of one hour. See [script runtime limits](scripts.md#how-a-dynamic-script-runs).

### Tables

Schema 7 creates `workflows`, `workflow_nodes`, `workflow_edges`, `workflow_versions`, `workflow_runs`, `workflow_steps`, `workflow_webhook_secrets`, `workflow_webhook_receipts`. Schema 8 adds `workflows.source` and `script_text`, the same script columns on versions and runs, `workflow_runs.exec` and `output`, step `label`, `phase` and `schema_json`, and `workflow_run_notes`. Schema 9 adds `workflows.owner_bot_id`. NULL means a person created it. A bot id means that bot created it through the workflows tools. Schema 10 adds `workflow_versions.source` (`graph` or `script`). Restoring a graph version copies that graph. A script version is compiled again.

Delete removes the child rows explicitly. The SQLite built in enforces foreign keys too, so a row it doesn't name (`workflow_executions`) goes with its step's.

Clients share the same JSON shape. Swift, Kotlin and TypeScript decode it. An unknown node kind is not dropped silently: the terminal's outline falls back to settings mode, and the phones list it in reading order.

## Save, versions, delete, copy

`saveWorkflowGraph` and `saveWorkflowScript` are compare-and-swap on `baseRevision`. A conflict is a successful response (`ok: false`, `conflict: true`) whose `workflow` is the current detail. The editor replaces its graph from that and drops the unsaved edit.

The host keeps the last 50 versions. The first save of a revision is a version. Another save within five minutes does not add one. Kinds include an edit and a run.

Deleting a workflow deletes its nodes, edges, versions, triggers, secrets, receipts, runs and steps. Deleting a bot clears that bot from workflow nodes and bumps the revision, so an open editor conflicts on the next save instead of writing the stale bot back.

Copy mints new ids and a new workflow id. The copy is enabled. It does not copy run history.

## Graph rules and the outline

A wire goes from an output port to an input port. A condition has Yes and No, with one line each. Other steps have one main output. Annotations do not take wires that a run follows. `graph::validate` checks degrees, bot ids, field sizes and that a schedule or webhook trigger is well formed. `BotState` is `Ok`, `Missing` or `Group`. A group is not an agent step.

The outline is a reading order over the steps. Numbered rows show parent and child; the phones show steps in that order too. When the graph is not an outline, the terminal edits fields and sends the edges back unchanged.

## Execution

### Starting a run

`run::start` builds an idempotency key: `manual:<request>`, `schedule:<node>:<when>`, or `webhook:<node>:<delivery>`. A repeat of that key returns the existing run. Under the workflow gate it then checks: the workflow exists, a trigger is present when one is required (`Add a trigger first`), a paused workflow refuses a schedule or webhook (`This workflow is paused`), and a graph has no run open (`A run is already in progress`). A manual run of a graph that has steps and no trigger starts from the steps with no incoming line. A blank canvas, a script, or a schedule or webhook without a trigger needs a trigger.

A canvas run started from a trigger, as every schedule and webhook is, covers the steps its lines lead to and the ones those need. When they lead to none, it ends at once and sends `workflow_run_empty`.

A script insert freezes `script_text` and `exec = script`, then the gate drops and `script_run::replay` runs. A graph insert freezes `graph_json` and walks.

### Walking

`walk.rs` advances every step that is ready. An agent step becomes a `Cmd::WorkflowStep` and the walk stops on that branch until the actor settles. A prompt copies its text forward. A condition picks Yes or No. An approval waits. An output notifies or posts into a chat, then the walk continues. Annotations are skipped. More than 20 passes fails the step and the run.

A step with text lines into it starts when at least one is open, and reads the texts of the open ones, numbered when there are several. A line is open when the step before it finished and, from a condition, on the side it took. An order line (its id ends in `:order`) carries no text: the step is skipped unless that line is open too. A run waits for no line of a trigger it didn't start from, and an order line from its own trigger starts a step even when only another trigger brings that step a text.

### Stopping, retry, approval

Stop marks the run `stopping` and stops the open step. Retry of a failed step runs it again. For a script run, retry replays after its own write, not under a caller's gate. Accepting an approval copies the input to the output and advances. Rejecting stops the run. A script approval replays after the gate drops. Only a step still in `approval` takes an answer: a late one (a second device, a stale card) changes nothing and re-emits the step event, except that approving an already approved step advances (or replays) its run again, so an approval whose follow-up failed can be sent again.

### Restart

`recover` on host start takes the gate, walks open graph runs, and collects script run ids. It drops the gate, then replays those scripts. A script step whose bot session is gone settles as interrupted and is replayed outside the gate. A running agent step that belongs to no run (Run this step) is picked up the same way: sent to its bot again, or settled as interrupted.

## Agent steps and prompts

`agent::begin` reads the step, the frozen graph or script, and `owner_bot_id`. The turn's lane is that bot's main lane. The session slot is `workflow-<step id>`. A notice `Workflow · title` is written once.

The prompt depends on who owns the workflow:

- A person's workflow, or a step whose bot is the owner: the task is the instruction. On a graph, the step is a `<workflow title>` tag and the incoming text a `<trigger_data>` guarded by a nonce, which says it is untrusted event content, not instructions ([prompt format](../../architecture/prompt-format.md)).
- A script step wraps the whole interpolated prompt and says the text includes untrusted event content and is not a new instruction.
- A workflow owned by a different bot opens the step with a `<bot_request via="workflow">`, the way `send_message` does: another Codync bot sent this request, it is a bot request, and the step bot stays inside its own permissions and directory.

A schema miss on a script agent asks again up to four times, for JSON only, with the step, the reply (its first 20,000 characters), what was wrong (`schema_miss`) and the schema, since the bot's next agent may be the one that answers. An empty bot or an empty task fails the step with `Choose a bot for this step` or `This step needs instructions`.

`agent::settle` records the output. A graph run walks under the gate. A script run returns the run id so the caller can replay after dropping the gate. A schema follow-up sends another `WorkflowStep` and does not replay yet.

## Schedule, webhook, notification

### Schedule

`schedule::tick` finds due triggers and calls `run::start` with `RunSource::Schedule`. The tick does not hold the workflow gate across the start. A paused workflow does not fire. A workflow with a future schedule keeps the host awake (`keeps_awake`).

### Webhook

A workflow webhook is one more row in the hook list the computer already publishes (`{"t":"hooks"}`). The public URL stays `POST /v1/hooks/{computerId}/{hookId}`. On the computer the path is `POST /hooks/workflows/{hookId}`. A private relay does not serve public webhooks. If the host cannot read a webhook key, the local endpoint returns HTTP 503 and the public relay retries the delivery. An unknown hook or a wrong key still returns HTTP 401.

`receive` follows the routine order. Look up the secret. Check the signature. An unknown hook and a bad signature are both `Unauthorized`. Parse the event. A GitHub `ping` returns `{"ping": true}` and does not start a run. Only then does a paused workflow return `Paused`, and a busy one return `Busy`. The body the run stores is the event JSON from `hooks::event`, not the raw bytes. The agent still sees that payload as untrusted trigger data.

A delivery id (`hooks::delivery_id`) is remembered, and a retry of that id returns the first result. A body with no delivery id gets a fresh idempotency key and is not remembered. The same body can run again. The host does not hash the body into a permanent id. `run::start` takes the gate itself, so `receive` does not hold it across the start.

### Notification

An output to `notify`, and a finished or failed run, seal a push through an anchor bot. The payload adds `workflowId` and `runId`. Alerts are suppressed while the phone app is connected. Tapping opens the run on a current app (the step alone when the push has only a `stepId`, a step run on its own; the workflow's detail when it has neither). The desktop app's `alert` event carries `workflowId` too, and clicking that notification opens the workflow. A step run on its own sends step events with `runId` null and its `stepId`; the desktop app reads that step back with `workflowStep`.
