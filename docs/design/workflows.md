# Workflows

A workflow on one computer is both a canvas graph and a script. This file is the spec of what the host and the four clients do. The canvas follows the same kind of workflow editor as OpenBot. The script follows the same idea as Claude Code dynamic workflows: a literal `meta`, an `agent()` call whose text can be checked against a schema, and a replay that returns cached calls. A run is one workflow task that coordinates those agent turns. It is not a second runtime, and Codync does not embed another product's session graph.

A workflow belongs to **one computer**. The graph is triggers, prompts, agents, conditions, approvals and outputs, joined by typed edges. The script is a restricted JavaScript program the host stores and runs. The desktop app (one codebase for macOS, Linux and Windows) draws the graph and can open the script. The terminal edits an outline when the graph is a list, and edits settings only when it is not. The iPhone and Android apps only view workflows and answer approvals. Saving, validation, schedules, webhooks and execution stay in the host.

Routines stay as they are. A routine is one instruction plus triggers on one bot (`host/src/routines/`, `docs/features/routines.md`). A workflow can call more than one bot on this computer in one run. The two are not merged, and nothing is migrated between them.

The behavior page is [docs/features/workflows.md](../features/workflows.md).

## What it looks like

On the desktop, a computer's workflow opens onto a dotted canvas. An empty canvas offers a trigger. After nodes are added, a trigger, an agent and an output sit left to right and are joined by wires. The trigger card chooses manual, schedule or webhook. The agent card chooses one bot on this computer; the task is on the card; the model name is that bot's current model and is read-only. The output card targets a notification or a chat. The bottom bar selects, pans, draws, and adds a note, a shape, text or a node. Zoom runs from 25% to 200%, with fit and a minimap. The minimap stays collapsed until its button is pressed. The zoom bar ends in Collapse, which folds both bottom bars into one Tools button (kept on the device); on a canvas narrowed by the chat the tools stand over the zoom, and History and Run show only their icons. Opening a workflow fits the canvas once. History lists the latest result and each run (number, time, duration). A workflow opens with the pan tool, so a drag looks around; V picks select. The window's list beside the canvas is the Threads list's (`WorkflowList.tsx`): each computer the computer filter shows, under its name (a click folds its workflows away, on this device, the heading then marking a run under way; starting or opening a workflow there unfolds it), and its workflows below, a run under way marked at the row's end (working the thinking orb, an approval amber); an offline computer says so in its place. The list's header holds the computer filter, Search (the workflows by title or computer, `search-items.tsx`) and `+` (a new workflow; with more than one computer, a menu of them picks where). The workflow's title above the canvas opens its versions, rename, duplicate, pin and delete. A port's arrow stands just off its card, and a click on an output port opens the add menu beside the card and puts the new step to its right. Beside the canvas is a chat (open until the window bar's toggle hides it; its edge drags it from 300 points wide, the canvas keeping 320; a page too narrow for both is covered by the chat) where the workflow is built by talking: a thread started there, with no bot unless one is picked, carries `setup.workflow` (`BotConfig::workflow` on the thread), so its `workflows` tools (given to it even without a bot) read, save and run that workflow only, whoever owns it. `read_workflow` lists the bots on this computer, a step may name any of them, and `save_workflow` refuses a script the canvas can't draw and asks on a card naming the bots the steps message. Each save is a version, so the canvas's history undoes it. A chat without a picked folder works in the workflow's own folder, `~/.codync/workflows/<id>`, beside the bots' own. The chats of each workflow are remembered on the device, newest first: Previous chats goes back to one, New chat starts another. `hello.workflowThreads` gates it.

On the phone, Workflows is a tab (the desktop's Lucide `workflow` mark: the iOS asset `workflow`, Android's `workflow` drawable); with more than one computer, a computer menu leads its header. The phone is **view only, plus approvals**: the list (each row a name and the latest status; touch and hold pins it on the bot list), a workflow's detail (its steps in reading order with the Mode menu for how much of each step shows, its triggers, its run history, the version line as text), its runs, and one run, where an approval step's **Approve** and **Reject** are the one action. No create, edit, run, stop, retry, pause, rename, delete, version restore or webhook rotation: those are the desktop's and the terminal's. A notification with a `runId` opens that run; one with only a `stepId` (a step run on its own) opens that step alone, read with `workflowStep`, its approval answered the same way; else the workflow's detail.

The four clients show one workflow, one run, and the same copy. A shape the terminal's outline cannot edit (more than one condition, a loop, or a canvas annotation) keeps its edges and annotations; the terminal edits step settings only. A script that expands while it runs is not rearranged in the outline.

## Decisions

**An agent step is one turn of that bot.** `Cmd::WorkflowStep` uses the existing bot actor, its own session, and the chat transcript. The host does not call a model vendor with a harness credential. There is no separate model node. `agent()` in a script is that same turn. A schema checks text the bot already wrote. The model name on the card comes from the bot. Changing the model is the bot's own setting.

**A condition matches text.** It does not ask a model. The operations are `contains`, `equals`, `regex` and `empty`. A match follows the Yes edge, otherwise the No edge. The condition's output is the text it received.

**Nodes that run** are the trigger (manual, schedule, webhook), prompt, agent, condition, approval, and output (a notification, or a message in a bot's chat). **Nodes the canvas draws and a run skips** are text, notes, shapes and ink. Images, assets, message triggers, and output to an external channel or a file are not in the enum, the add menu, or the database check.

**One workflow has one open run.** A schedule that fires during a run is skipped and the next fire moves forward. A webhook that arrives while a run is open is `busy`. It is not queued.

**A loop has a cap.** One node runs at most 20 times in one run (`MAX_PASSES`). The 21st is a failure, `This step repeated too many times`, and the run fails. The bot is not called again.

**A workflow can be paused.** `enabled` defaults to on. Off, the schedule does not fire and a webhook is refused. The open run finishes. Pausing does not bump the graph revision.

**Copying a workflow mints new node and edge ids.** Idempotency keys are per workflow. New ids keep pins, links and drafts from pointing at the copy's old nodes.

**Workflow events are not in the global rev.** Older clients drop an event type they do not know. A workflow event has no `rev` and is not an entry. An old app's `since` cursor keeps following bots and entries.

**A push still needs a bot.** `push::notify` takes the bot, and the sealed payload also carries `workflowId` and `runId`. An old app opens that bot. A new app opens the run.

**The phone has no canvas.** Coordinates, ink, notes and shapes stay as the desktop saved them.

**No graph-editor library.** The desktop canvas is its own camera, edges and hit tests. Nodes are React components.

## This version, and later

Shipped with the host and the four clients: the graph, the script, runs, schedules, webhooks, approvals, notifications, version history, the desktop canvas, the terminal outline (create, edit, source), and the phones' read-only screens with approvals.

Not in this version:

| Capability | Why it waits |
|---|---|
| A model node | There is no path that calls a vendor for a plain completion. Keys in the voice vault are for calls. |
| Image and asset nodes | A run's port is `text`. |
| A message trigger | Codync has no separate "place a message arrived" model for this. |
| Output to an external channel or a file | Output is a notification or a bot chat. |
| Condition `ask` | A bot judging yes or no would be a new step, after the agent session path stays stable. |
| A canvas, or editing, on the phone | The phone views and approves; building is the desktop's and the terminal's. |
| One graph across computers | The product is one computer. Bots on another computer are not in the agent picker. |
| A script calling another workflow | One run freezes one script. Nesting would open another workflow's run. |
| A token budget, or a git worktree per step | Usage still comes from each bot's harness. |
| Running the script with Node or a bot's shell | The host runs it with `boa_engine`, in a child process. The script is a column on the workflow, not a file in the user's repo. |

## Architecture

```text
phone / desktop / terminal
    render the graph and the run, send intents
        │  POST /api/<method>    GET /events (a workflow event, no rev)
        ▼
host/src/workflows/          graph, script, versions, runs, walk or replay, schedule, webhook
        │  Cmd::WorkflowStep
        ▼
host/src/agent/bot/          the existing queue, session and turn
        │
        ▼
a "Workflow · title" notice in that bot's chat, and the turn
```

The host owns the logic. A client does not keep the authority copy of the graph and does not compute the next fire. The client uses the same pure function to reject a wire as the pointer comes up. The host checks again on save. The client's answer does not count.

One computer, one host, one SQLite database. Each computer has its own list. The client calls through that computer's store. Lists are not merged at the account.

| | Routine | Workflow |
|---|---|---|
| Owner | One bot | One computer. A bot-created workflow also records that bot. |
| Storage | The `routines.v1` JSON value | Schema 7 tables, schema 8 script columns, schema 9 `owner_bot_id`, schema 10 version source |
| Body | One instruction | A graph and a script |
| Into the actor | `Cmd::Routine` | `Cmd::WorkflowStep` |
| Session slot | `routine-<run id>` | `workflow-<step id>` |
| User stops the bot | Stop ends the current turn | The same Stop. A workflow step becomes `stopped`, and the run finishes from the walk. |

A workflow is not written into `routines.v1`, and a trigger does not secretly create a routine. The next fire uses the exported `routines::Trigger::next`. Schedule preview and webhook `authorized` are called, not copied.

## Script and canvas

The canvas and the script are two faces of one workflow. A person draws on the desktop. A bot reads and rewrites the script. The host stores one `revision`. Triggers (manual, schedule, webhook), pause, secrets and keep-awake follow the trigger nodes. They are not written into the script. The script is the body after a trigger fires.

`workflows.source` is `graph` or `script`. A run's `source` is a different field: `manual`, `schedule` or `webhook`. `workflow_runs.exec` is `graph` or `script`, copied when the run starts. Do not fold these into one enum.

- Saving a `graph` canvas keeps `graph` and regenerates `script_text`. Execution uses `walk.rs`. The generated script is for people and for bots. It is not executed again.
- Saving a `script` canvas may change triggers, annotations and strokes. `saveWorkflowGraph` rejects a body node (prompt, agent, condition, approval, output) with `This workflow is a script. Edit the script to change its steps.` A save that passes does not change `script_text` or `source`.
- Saving a script from a bot or the script panel parses it first. Identical text and unchanged triggers do not bump `revision`. A script in the static subset compiles back to body nodes and `source` becomes `graph`. Anything else that passes the checks stays `source = script` and runs by replay.
- The two executors do not run the same run.

The static subset is the shape the canvas can already draw (`script_draw.rs`): prompts, `agent`, `approval` and `output` one after another, and conditions with any number of steps on each side, further conditions included. `parallel`, `pipeline`, loops, `phase`, `log`, arrow functions and `.map` make a dynamic script. The canvas does not split that body into draggable nodes.

Every trigger has a text line to each step that reads `args.input`. When the first step doesn't read it, every trigger has an order line to that step, so a schedule or a webhook starts it too. Only reading a script draws that line: a step left unconnected on the canvas runs with the whole workflow, not from a trigger.

A condition is an `if` that asks `a.includes("x")`, `a === "x"`, `match(a, "x")` or `a.trim() === ""`. Its lines on the canvas:

- The first step on a side takes that side's one line. It is a text line when the step reads exactly what the condition tested, else an order line beside the step's own text lines.
- A later step takes its text lines, and an order line from the step before it when it doesn't read that one.
- A step after both sides reads a `let` each side sets to a text it hands on, with a line from each side.

Any open text line starts a step ([walking](#walking)), so some orders have no lines, and such a script stays a script: a later step on a side that reads both the step before it and a text from before the condition, and a step after a condition that doesn't read a text each side hands on (a `return` on a side is one reason). So does a script whose output shows words of its own, because an output has no text field, and one that returns a call it doesn't await, such as `return output(…)`. A step's words reach its bot apart from the text it reads, so a sum of more than two parts is drawn only when an empty line ends its words (`"Look." + "\n\n" + args.input`); `"words" + text` always is.

The generated script makes the calls the canvas makes and leaves nothing out, but not every canvas can be drawn from it again. One with two conditions beside each other can't, nor one where a line from before a condition leads past it or into a side beside the side's own text (its script lists every step with a test of what reached it). Saving such a script makes the workflow a script. Scripts the host wrote before 2.65 said less than their canvas, and one of those is written again when it is read (`script::current`).

Compiling back onto the graph keeps trigger ids, positions, schedules and webhook secrets. Annotations and strokes stay. So does a line back to an earlier step, which a script has no words for, unless its side of the condition leads somewhere else now. A `// @node <id>` comment reuses that id when the kind matches. Otherwise the body nodes get new ids, in columns starting at x = 480, then +400, y = 80. Triggers are not moved back to x = 80.

### What a script looks like

At most 65,536 bytes. `meta` is a literal object the host can read before the run: `name`, `description`, and optional `phases`. The default export is one async function. Its parameter is a destructure of the names the host provides: `agent`, `parallel`, `pipeline`, `phase`, `log`, `args`, `approval`, `output`. `args.input` is the trigger payload.

```javascript
export const meta = { name: "Review", description: "", phases: ["Read", "Write"] }

export default async function ({ agent, approval, output, args }) {
  const text = await agent("bot-id", args.input, { label: "Read", schema: { type: "string" } })
  await approval("Ship?")
  await output({ target: "notify", text })
  return ""
}
```

`agent` takes a bot id, a prompt, and an optional object (`label`, `phase`, `schema`). At most 100 calls. `parallel` and `pipeline` take at most 64 items. A pipeline has at most 8 stages. The schema is a subset: object, array, string, number, boolean, null, plus `enum` and `items`.

Taken from dynamic workflows: the orchestration itself does not spend a model call; `meta` is a literal; an agent output can carry a schema; `parallel` is a barrier; `pipeline` streams items through stages; a replay returns a finished `agent()` from the cache. Judgment stays in the bot's prompt. Order, preconditions and the stop rule stay in the host.

Not taken: renaming the trigger command, an orchestrator model turn, `Date.now`, `Math.random`, reading files, starting processes, network access, a failed `agent()` becoming `null` so the script continues, 1000 calls in one run, 4096 items in one `parallel`, a `budget` object, `isolation: "worktree"`, and `workflow()` inside a script.

### How a dynamic script runs

A script run is a child process, `codync-host workflow-script`, not a turn on the host's async runtime. The parent writes one JSON request to the child's stdin and reads one JSON reply from stdout. The parent kills the child after 2 seconds (`SCRIPT_WALL`). On Unix the child sets `RLIMIT_AS` to the address space it already uses plus 128 MiB (`SCRIPT_MEMORY`). On Windows the job object's `JOB_OBJECT_LIMIT_PROCESS_MEMORY` is the memory already committed plus that same allowance. An absolute 128 MiB cap is smaller than the host binary, so the child would die before it could reply. The host's plain `main` dispatches `workflow-script` (`workflows::script_child`) before `host_main` starts the tokio runtime, so the child sets its cap with one thread: under `#[tokio::main]` the runtime's worker threads were still starting and could abort the child, which showed only as `This workflow's script didn't finish` (#784). A child that gives no reply sends `workflow_script_failed` ([analytics events](../reference/analytics-events.md)). Tests call the interpreter in-process, because the test binary is not the host command.

Inside the child, boa's `RuntimeLimits` apply: 10,000 loop iterations, recursion 64, operand stack 1,024. That replaces an instruction counter. The counter did not count native calls, so a catastrophic `String.match` or a growing string could hang a worker. `RegExp` is removed, and `String.prototype` `match`, `matchAll`, `replace`, `replaceAll` and `search` throw `This script uses "RegExp", which isn't available`. The host's own `match()` uses the `regex` crate, which is linear.

The child does not run while the workflow gate is held. `run::start` holds the gate for the check and the insert, drops it, then replays. Settle, decide, recover and retry do the same: the database change is under the gate, the replay is after it. A graph walk stays under the gate. The mutex is not reentrant, so a caller that already holds the gate must not call `start`.

A value returned to the host is walked in JavaScript to a depth of 32 (`SCRIPT_JSON_DEPTH`) before `to_json`. Deeper than that is `too deep`.

### Parsing is not the sandbox

`check` rejects source whose bracket depth outside strings and comments is above 64 (`SCRIPT_PARSE_DEPTH`), then parses on an 8 MiB thread. The static walk visits `for`, `for...in`, `for...of`, `try` and `switch` bodies, so `eval` inside them is rejected at save. A script can use the names it makes itself: what it declares (destructured or not), a loop's variable, a function's parameters and what `catch` caught. That walk is a filter. The limits above are the sandbox. A script that passes the walk can still be stopped by the loop limit, the wall clock or the memory cap.

### How a bot changes one

The built-in workflows MCP server stays attached. Its tools see only workflows whose `owner_bot_id` is that bot. A workflow a person created has `owner_bot_id` NULL and is not listed, read, saved or run by a bot. For another bot's workflow the tool says to ask that bot with `send_message`.

`save_workflow` and `run_workflow` always wait for an approval card, including when the bot's mode asks nothing (Bypass permissions, Full access, `approveAll`). That is the path a prompt injection would use. The card is clipped to the manage-tool limit (`MAX_CARD_DETAIL`) instead of refusing a long script. A save card names the title, the length, the triggers the save gives (a new workflow's always, a schedule in words), and that a new workflow starts enabled. The triggers are checked before the card, so the user isn't asked for a save that then fails on them. A run card says the workflow can message the bots in its steps, including their tools and computer use. The Workflows MCP timeout is the approval timeout plus 30 seconds.

Every `agent()` in a bot-saved script must name that bot. An empty id, a dynamic id, or another bot's id is `Name your own bot in agent()`. A person can still put any bot on a graph. The host frames that step when it runs (below).

### Canvas and outline

Desktop wires are the graph. The terminal's outline is `outline.rs`. Source retargeting (`source.rs`) moves a step onto a node, Yes, No, or both (`*yes`, `*no`, `*both`). A draft trigger uses `*trigger`. Outputs and prompts are not sources. A condition does not grow a Yes/No source of its own, because composing the outline folds those into the following step. "Both branches" stays.

## Data model

### Rust types

`NodeKind`: `trigger`, `prompt`, `agent`, `condition`, `approval`, `output`, `text`, `note`, `shape`. The first six run. The last three are annotations, plus ink strokes on the graph.

`TriggerKind`: `manual`, `schedule`, `webhook`. `Branch`: `yes`, `no`. `PortType` is `text` only. `RunSource`: `manual`, `schedule`, `webhook`. `RunStatus` and `StepStatus` are enums, not free strings.

A node has `id`, `kind`, `at`, `fields`, and optional schedule, size and style. Fields are a string map. The agent field `botId` is a bot on this computer. `task` is the instruction. A condition has `op` and `value`. An output has `target` (`notify` or `chat`) and, for chat, `botId`.

### Limits

Shared by a save and a run, in `host/src/workflows/limits.rs`: 200 nodes, 400 edges, 500 strokes, 1 MiB of graph JSON, 32,000 characters of input, 2,000 steps in one run, 20 passes, 50 versions, a version gap of five minutes, a step timeout of one hour, a script of 65,536 bytes, 100 script calls, 64 parallel items, 8 pipeline stages, 20 phases. Script runtime limits are in the section above.

### Tables

Schema 7 creates `workflows`, `workflow_nodes`, `workflow_edges`, `workflow_versions`, `workflow_runs`, `workflow_steps`, `workflow_webhook_secrets`, `workflow_webhook_receipts`. Schema 8 adds `workflows.source` and `script_text`, the same script columns on versions and runs, `workflow_runs.exec` and `output`, step `label`, `phase` and `schema_json`, and `workflow_run_notes`. Schema 9 adds `workflows.owner_bot_id`. NULL means a person created it. A bot id means that bot created it through the workflows tools. Schema 10 adds `workflow_versions.source` (`graph` or `script`). Restoring a graph version copies that graph. A script version is compiled again.

SQLite foreign keys are off. Delete removes the child rows explicitly.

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

`run::start` builds an idempotency key: `manual:<request>`, `schedule:<node>:<when>`, or `webhook:<node>:<delivery>`. A repeat of that key returns the existing run. Under the workflow gate it then checks: the workflow exists, a trigger is present when one is required (`Add a trigger first`), a paused workflow refuses a schedule or webhook (`This workflow is paused`), and no run is open (`A run is already in progress`). A manual run of a graph that has steps and no trigger starts from the steps with no incoming line. A blank canvas, a script, or a schedule or webhook without a trigger needs a trigger.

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

- A person's workflow, or a step whose bot is the owner: the task is the instruction. On a graph, the step is a `<workflow title>` tag and the incoming text a `<trigger_data>` guarded by a nonce, which says it is untrusted event content, not instructions ([prompt format](../architecture/prompt-format.md)).
- A script step wraps the whole interpolated prompt and says the text includes untrusted event content and is not a new instruction.
- A workflow owned by a different bot opens the step with a `<bot_request via="workflow">`, the way `send_message` does: another Codync bot sent this request, it is a bot request, and the step bot stays inside its own permissions and directory.

A schema miss on a script agent asks for JSON only, up to the pass cap. That prompt says the step, the reply, what was wrong with it (`schema_miss`) and the schema again, since the bot's next agent may be the one that answers it. An empty bot or an empty task fails the step with `Choose a bot for this step` or `This step needs instructions`.

`agent::settle` records the output. A graph run walks under the gate. A script run returns the run id so the caller can replay after dropping the gate. A schema follow-up sends another `WorkflowStep` and does not replay yet.

## Schedule, webhook, notification

### Schedule

`schedule::tick` finds due triggers and calls `run::start` with `RunSource::Schedule`. The tick does not hold the workflow gate across the start. A paused workflow does not fire. A workflow with a future schedule keeps the host awake (`keeps_awake`).

### Webhook

A workflow webhook is one more row in the hook list the computer already publishes (`{"t":"hooks"}`). The public URL stays `POST /v1/hooks/{computerId}/{hookId}`. On the computer the path is `POST /hooks/workflows/{hookId}`. A private relay does not serve public webhooks. No new cloud route.

`receive` follows the routine order. Look up the secret. Check the signature. An unknown hook and a bad signature are both `Unauthorized`. Parse the event. A GitHub `ping` returns `{"ping": true}` and does not start a run. Only then does a paused workflow return `Paused`, and a busy one return `Busy`. The body the run stores is the event JSON from `hooks::event`, not the raw bytes. The agent still sees that payload as untrusted trigger data.

A delivery id (`hooks::delivery_id`) is remembered, and a retry of that id returns the first result. A body with no delivery id gets a fresh idempotency key and is not remembered. The same body can run again. The host does not hash the body into a permanent id. `run::start` takes the gate itself, so `receive` does not hold it across the start.

### Notification

An output to `notify`, and a finished or failed run, seal a push through an anchor bot. The payload adds `workflowId` and `runId`. Alerts are suppressed while the phone app is connected. Tapping opens the run on a current app (the step alone when the push has only a `stepId`, a step run on its own; the workflow's detail when it has neither). The desktop app's `alert` event carries `workflowId` too, and clicking that notification opens the workflow. A step run on its own sends step events with `runId` null and its `stepId`; the desktop app reads that step back with `workflowStep`.

## API and events

`hello.workflows` is `true`. Missing that field means the computer is too old to show the entry. This does not raise `minApp`.

Methods, all `POST /api/<method>`:

| Method | Role |
|---|---|
| `workflows` | List workflows on this computer. |
| `workflow` | One workflow. `reveal` includes webhook secrets. |
| `createWorkflow` | A person creates one. `owner_bot_id` stays null. |
| `saveWorkflowGraph` | Compare-and-swap the graph. |
| `saveWorkflowScript` | Compare-and-swap the script. |
| `renameWorkflow` | Title. |
| `deleteWorkflow` | Delete the row and its children. |
| `setWorkflowEnabled` | Pause or resume. |
| `workflowVersions` / `workflowVersion` / `restoreWorkflowVersion` | History. |
| `startWorkflowRun` / `stopWorkflowRun` / `workflowRuns` / `workflowRun` | Runs. |
| `workflowStep` / `decideWorkflowStep` / `runWorkflowStep` / `stopWorkflowStep` / `retryWorkflowStep` | One step (`workflowStep` reads one, for a step run on its own). |
| `rotateWorkflowWebhook` | Replace the secret. The old one stops at once. |
| `workflowCall` | The bot MCP tools. Requires `botId`. Async, because save and run wait for approval. |

Live events are `{"type":"workflow","change":"graph"|"enabled"|"run"|"step"|"deleted","workflowId","runId"}`. They are not in the catch-up list and they have no `rev`. Clients that do not know the type ignore it. Applying one refreshes the workflow. It does not bump the rev cursor.

Analytics, when on, count feature use from `api::dispatch`. They do not include titles, scripts or step text. A script the host refuses, and a save that takes the steps off the canvas, send `workflow_script_save_failed` with the kind of problem only, and a canvas run that starts no step sends `workflow_run_empty` with what started it ([analytics events](../reference/analytics-events.md)).

## Desktop canvas

`apps/desktop/src/renderer/views/workflows/`. The canvas is React. Camera, edges and hit tests are pure functions. The add-node menu uses the same light and dark tokens as the rest of the app, not a separate color set for each kind. Note and shape colors stay the six user picks. Fit runs when a workflow is opened. An already-open canvas is not fitted again on an unrelated refresh. The script panel uses the script icon. There is no step sheet on the desktop: a node is edited on the canvas. Creating a workflow there starts from an empty graph.

Platform differences go through `window.codync.platform` or the main process.

## iPhone

`apps/ios/Kit/Sources/CodyncKit/Models/Workflow.swift` and `apps/ios/Kit/Sources/CodyncUI/Workflows/`. List, detail, runs and run, read only but for an approval step's Approve and Reject. Controls are the shared ones; menus stay the system menus.

Deep link: `codync-dev://workflows` in the Dev app. A notification with `workflowId` opens the run (`runId`), else the step run on its own (`stepId`), else the workflow, and clears an open chat first.

## Android

The same screens, in `apps/android`, on the `design` module. A change still lands in both phone apps together.

## Terminal

`host/src/tui/`. The list, the outline, and a run. Source is a setting that cycles the targets `source.rs` offers. No canvas and no pixels in the tests. Keys edit the outline and the host methods are the ones the other clients call.

## Copy

Catalogs are the seven files under `apps/ios/Kit/Sources/CodyncKit/Resources/Languages/`. Desktop tests require the same keys. Reuse a key. `Task` is the task caption. Do not pass a pre-translated sentence through `L10n.tr` when it still contains a key, and do not pass an untranslated `1 · Yes`.

User-facing errors the host returns, and clients show as-is, include: `Add a trigger first`, `This workflow is paused`, `A run is already in progress`, `This workflow is a script. Edit the script to change its steps.`, `This step repeated too many times`, `Choose a bot for this step`, `This script is nested too deeply`, `This script uses "RegExp", which isn't available`, `This workflow's script didn't finish`, `Name your own bot in agent()`, and `workflow not found among yours`.

## Tests

Host unit tests sit next to the modules: graph validation, outline, source retarget, the static script subset, the calls a script makes against those of its canvas (both ways), `eval` inside `for` rejected at save, a deeply nested script rejected before the recursive parser, a tight loop stopped by the iteration limit, and a catastrophic `match` rejected instead of hanging. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --bin codync-host`.

iOS: `apps/ios/Kit/Tests/CodyncKitTests/WorkflowTests.swift`, Swift Testing, decode and outline. Package tests use an iOS 26 simulator.

Android: `WorkflowTest.kt`.

Terminal: key tests in the workflows modules, not pixels.

End to end, after the change, on the computer under test: desktop `npm run dev` through create, connect, run and history; the iPhone simulator through the list, detail, a run and an approval; the Android emulator through the same path when the SDK is installed. A canvas check is the flow, not a single screenshot.

## Next

The implementation order that used to live here is done. What is left:

- Walk the changed flow on the desktop app, the iPhone simulator, and the Android emulator, and record the result. The Android SDK is not on every machine; say so when that pass cannot run.
- Confirm a webhook `ping` does not start a run, and that a delivery with no id can run again, against a live host.
- A phone canvas or phone editing, a model node, image nodes, message triggers, output beyond a notification or a chat, condition `ask`, a script calling another workflow, a token budget, and worktree isolation. Those stay in the table above.
- Keep the user manual (`web/content/docs/workflows.mdx`) aligned when a person can see the change. This design file stays the spec.
