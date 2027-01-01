---
description: Read before changing how Codync saves a workflow, runs its steps or renders its canvas.
---

# Workflows

A workflow on one computer is both a canvas graph and a script. This file is the spec of what the host and the four clients do. The canvas follows the same kind of workflow editor as OpenBot. The script follows the same idea as Claude Code dynamic workflows: a literal `meta`, an `agent()` call whose text can be checked against a schema, and a replay that returns cached calls. A run is one workflow task that coordinates those agent turns. It is not a second runtime, and Codync does not embed another product's session graph.

A workflow belongs to **one computer**. The graph is triggers, prompts, agents, conditions, approvals and outputs, joined by typed edges. The script is a restricted JavaScript program the host stores and runs. The desktop app (one codebase for macOS, Linux and Windows) draws the graph and can open the script. The terminal edits an outline when the graph is a list, and edits settings only when it is not. The iPhone and Android apps show workflows, start and stop runs, retry failed steps and answer approvals. Saving, validation, schedules, webhooks and execution stay in the host.

Routines stay as they are. A routine is one instruction plus triggers on one bot (`host/src/routines/`, `docs/features/routines.md`). A workflow can call more than one bot on this computer in one run. The two are not merged, and nothing is migrated between them.

The behavior page is [docs/features/workflows.md](../features/workflows.md).

- [Scripts and canvas](workflows/scripts.md) covers conversion, parsing and replay.
- [Data and execution](workflows/execution.md) covers storage, limits, graph traversal, approvals and triggers.

## Contents

- [What it looks like](#what-it-looks-like)
- [Decisions](#decisions)
- [This version, and later](#this-version-and-later)
- [Architecture](#architecture)
- [API and events](#api-and-events)
- [Desktop canvas](#desktop-canvas)
- [iPhone](#iphone)
- [Android](#android)
- [Terminal](#terminal)
- [Copy](#copy)
- [Tests](#tests)
- [Next](#next)

## What it looks like

On the desktop, a computer's workflow opens onto a dotted canvas. An empty canvas offers a trigger. After nodes are added, a trigger, an agent and an output sit left to right and are joined by wires. The trigger card chooses manual, schedule or webhook. The agent card chooses one bot on this computer; the task is on the card; the model name is that bot's current model and is read-only. The output card targets a notification or a chat. The bottom bar selects, pans, draws, and adds a note, a shape, text or a node. Zoom runs from 25% to 200%, with fit and a minimap. The minimap stays collapsed until its button is pressed. The zoom bar ends in Collapse, which folds both bottom bars into one Tools button (kept on the device); on a canvas narrowed by the chat the tools stand over the zoom, and History and Run show only their icons. Opening a workflow fits the canvas once. History lists the latest result and each run (number, time, duration). A workflow opens with the pan tool, so a drag looks around; V picks select. The window's list beside the canvas is the Threads list's (`WorkflowList.tsx`): each computer the computer filter shows, under its name (a click folds its workflows away, on this device, the heading then marking a run under way; starting or opening a workflow there unfolds it), and its workflows below, a run under way marked at the row's end (working the thinking orb, an approval amber); an offline computer says so in its place. The list's header holds the computer filter, Search (the workflows by title or computer, `search-items.tsx`) and `+` (a new workflow; with more than one computer, a menu of them picks where). The workflow's title above the canvas opens its versions, rename, duplicate, pin and delete. A port's arrow stands just off its card, and a click on an output port opens the add menu beside the card and puts the new step to its right. Beside the canvas is a chat (open until the window bar's toggle hides it; its edge drags it from 300 points wide, the canvas keeping 320; a page too narrow for both is covered by the chat) where the workflow is built by talking: a thread started there, with no bot unless one is picked, carries `setup.workflow` (`BotConfig::workflow` on the thread), so its `workflows` tools (given to it even without a bot) read, save and run that workflow only, whoever owns it. `read_workflow` lists the bots on this computer, a step may name any of them, and `save_workflow` refuses a script the canvas can't draw and asks on a card naming the bots the steps message. Each save is a version, so the canvas's history undoes it. A chat without a picked folder works in the workflow's own folder, `~/.codync/workflows/<id>`, beside the bots' own. The chats of each workflow are remembered on the device, newest first: Previous chats goes back to one, New chat starts another. `hello.workflowThreads` gates it.

On the phone, Workflows is a page of the [Extensions tab](ui-conventions/phone-navigation.md#extensions) (its card has the desktop's Lucide `workflow` mark: the iOS asset `workflow`, Android's `workflow` drawable); with more than one computer, the badge in its bar picks whose. The phone keeps definitions read-only. It shows the list (each row a name and the latest status; touch and hold pins it on the bot list), a workflow's detail (its steps in reading order with the Mode menu for how much of each step shows, its triggers, its run history, the version line as text), its runs, and one run, where **Stop** ends an active run, **Retry** retries a failed step and **Approve** or **Reject** answers a pending approval. **Run now** starts a manual run from the detail. No create, edit, pause, rename, delete, version restore or webhook rotation: those are the desktop's and the terminal's. A notification with a `runId` opens that run; one with only a `stepId` (a step run on its own) opens that step alone, read with `workflowStep`, its approval answered the same way; else the workflow's detail.

The four clients show one workflow, one run, and the same copy. A shape the terminal's outline cannot edit (more than one condition, a loop, or a canvas annotation) keeps its edges and annotations; the terminal edits step settings only. A script that expands while it runs is not rearranged in the outline.

## Decisions

**An agent step is one turn of that bot.** `Cmd::WorkflowStep` uses the existing bot actor, its own session, and the chat transcript. The host does not call a model vendor with a harness credential. There is no separate model node. `agent()` in a script is that same turn. A schema checks text the bot already wrote. The model name on the card comes from the bot. Changing the model is the bot's own setting.

**A condition matches text.** It does not ask a model. The operations are `contains`, `equals`, `regex` and `empty`. A match follows the Yes edge, otherwise the No edge. The condition's output is the text it received.

**Nodes that run** are the trigger (manual, schedule, webhook), prompt, agent, condition, approval, and output (a notification, or a message in a bot's chat). **Nodes the canvas draws and a run skips** are text, notes, shapes and ink. Images, assets, message triggers, and output to an external channel or a file are not in the enum, the add menu, or the database check.

**One graph has one open run.** Script runs have independent journals and can overlap. For a graph: A schedule that fires during a run is skipped and the next fire moves forward. A webhook that arrives while a run is open is `busy`. It is not queued.

**A loop has a cap.** One node runs at most 20 times in one run (`MAX_PASSES`). The 21st is a failure, `This step repeated too many times`, and the run fails. The bot is not called again.

**A workflow can be paused.** `enabled` defaults to on. Off, the schedule does not fire and a webhook is refused. The open run finishes. Pausing does not bump the graph revision.

**Copying a workflow mints new node and edge ids.** Idempotency keys are per workflow. New ids keep pins, links and drafts from pointing at the copy's old nodes.

**Workflow events are not in the global rev.** Older clients drop an event type they do not know. A workflow event has no `rev` and is not an entry. An old app's `since` cursor keeps following bots and entries.

**A push still needs a bot.** `push::notify` takes the bot, and the sealed payload also carries `workflowId` and `runId`. An old app opens that bot. A new app opens the run.

**The phone has no canvas.** Coordinates, ink, notes and shapes stay as the desktop saved them.

**No graph-editor library.** The desktop canvas is its own camera, edges and hit tests. Nodes are React components.

## This version, and later

Shipped with the host and the four clients: the graph, the script, runs, schedules, webhooks, approvals, notifications, version history, the desktop canvas, the terminal outline (create, edit, source), and run controls and approvals on both phones.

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
| Running the script with Node or a bot's shell | The host runs it with `boa_engine`, in a child process. The editable script lives in a computer file or a linked project. |

## Architecture

```text
phone / desktop / terminal
    render the graph and the run, send intents
        │  POST /api/<method>    GET /events (a workflow event, no rev)
        ▼
host/src/workflows/          scripts, versions, runs, replay, schedules and webhooks
        │  host/crates/workflow/ validates graphs and decides the next steps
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

A workflow is not written into `routines.v1`, and a trigger does not secretly create a routine. Both use `codync_schedule::Trigger::next` for the next fire. Schedule preview and webhook `authorized` are called, not copied.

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

`apps/ios/Kit/Sources/CodyncKit/Models/Workflow.swift` and `apps/ios/Kit/Sources/CodyncUI/Workflows/`. List, detail, runs and run, with Run now, Stop, Retry, Approve and Reject. Controls are the shared ones; menus stay the system menus.

Deep link: `codync-dev://workflows` in the Dev app. A notification with `workflowId` opens the run (`runId`), else the step run on its own (`stepId`), else the workflow, and clears an open chat first.

## Android

The same screens, in `apps/android`, on the `design` module. A change still lands in both phone apps together.

## Terminal

`host/src/tui/`. The list, the outline, and a run. Source is a setting that cycles the targets `source.rs` offers. No canvas and no pixels in the tests. Keys edit the outline and the host methods are the ones the other clients call.

## Copy

Every phrase is in all ten [catalogs](../guides/localization.md). Reuse a key. `Task` is the task caption. Do not pass a pre-translated sentence through `L10n.tr` when it still contains a key, and do not pass an untranslated `1 · Yes`.

User-facing errors the host returns, and clients show as-is, include: `Add a trigger first`, `This workflow is paused`, `A run is already in progress`, `This workflow is a script. Edit the script to change its steps.`, `This step repeated too many times`, `Choose a bot for this step`, `This script is nested too deeply`, `This script uses "RegExp", which isn't available`, `This workflow's script didn't finish`, `Name your own bot in agent()`, and `only a workflow's creator can read or change its script through these tools`.

## Tests

Host unit tests sit next to the modules: graph validation, outline, source retarget, the static script subset, the calls a script makes against those of its canvas (both ways), `eval` inside `for` rejected at save, a deeply nested script rejected before the recursive parser, a tight loop stopped by the iteration limit, and a catastrophic `match` rejected instead of hanging. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --bin codync-host`.

iOS: `apps/ios/Kit/Tests/CodyncKitTests/WorkflowTests.swift`, Swift Testing, decode and outline. Package tests use an iOS 26 simulator.

Android: `WorkflowTest.kt`.

Terminal: key tests in the workflows modules, not pixels.

End to end, after the change, on the computer under test: desktop `npm run dev` through create, connect, run and history; the iPhone simulator through the list, detail, a run and an approval; Android through the same path [in the cloud](../guides/test-stack/in-the-cloud.md). A canvas check is the flow, not a single screenshot.

## Next

The implementation order that used to live here is done. What is left:

- Walk the changed flow on the desktop app and the iPhone simulator, and Android's [in the cloud](../guides/test-stack/in-the-cloud.md), and record the result.
- Confirm a webhook `ping` does not start a run, and that a delivery with no id can run again, against a live host.
- A phone canvas or phone editing, a model node, image nodes, message triggers, output beyond a notification or a chat, condition `ask`, and a script calling another workflow. Those stay in the table above.
- Keep the user manual (`web/content/docs/workflows.mdx`) aligned when a person can see the change. This design file stays the spec.
