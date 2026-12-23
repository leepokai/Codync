# Learning from LoopForge

Status: **proposed** (2026-12-20). Nothing on this page is built. It records what
[LoopForge](https://github.com/Tencent/LoopForge) does, what Codync already covers, and which
mechanisms are worth taking. It does not start any of those changes.

Sources, read on 2026-12-20 from a local checkout of LoopForge `main` at `be0cd5d1`:
[README.zh-CN.md](https://github.com/Tencent/LoopForge/blob/main/README.zh-CN.md),
[docs/architecture.md](https://github.com/Tencent/LoopForge/blob/main/docs/architecture.md),
[docs/conversation-workspaces.md](https://github.com/Tencent/LoopForge/blob/main/docs/conversation-workspaces.md),
[docs/conversation-native-cli.md](https://github.com/Tencent/LoopForge/blob/main/docs/conversation-native-cli.md),
[docs/token-pricing.md](https://github.com/Tencent/LoopForge/blob/main/docs/token-pricing.md),
[docs/rsi-workbench.md](https://github.com/Tencent/LoopForge/blob/main/docs/rsi-workbench.md),
[docs/sop-conditional-routing.md](https://github.com/Tencent/LoopForge/blob/main/docs/sop-conditional-routing.md),
[docs/open-source-scope.md](https://github.com/Tencent/LoopForge/blob/main/docs/open-source-scope.md),
and the matching Codync pages named below. LoopForge's own `docs/validation.md` is a 2026-10-16
record and is not treated as current proof.

Codync is a personal agent remote: named bots on the user's computer, messaged from the phone
([roadmap](../roadmap.md)). LoopForge is a self-hosted team delivery workbench. The useful
borrowings are mechanisms that help the personal flow (daily conversation, project task, result,
back). Team accounts, a requirement board, Docker-socket workspaces and enterprise IM stay out.

## What LoopForge is

LoopForge (Tencent, MIT) orchestrates coding-agent CLIs. It does not replace them. A person
either talks to a Main Bot, or runs a LOOP: a reusable delivery graph of agent, script, human
gate and sub-LOOP nodes. Both paths hang off the same requirement, so a change can be traced
to the original request and counted in delivery and cost.

| | Talk to the Main Bot | Run a LOOP |
|---|---|---|
| Fits | Exploration, a quick fix, iteration | A fixed sequence that needs a signature |
| How it runs | The Main Bot opens a conversation workspace (a Docker or native sandbox with the project) and calls project roles as sub-agents | The engine runs agent, script, human-gate and sub-LOOP nodes, each run in its own sandbox |
| How a person steers | Queue a message, or steer to interrupt; pause, resume or take over a running LOOP | Approve a gate, send work back to a named step, retry or rerun from any node |
| Deliverable | A PR/MR, or a direct push to a shared branch | Documents, code or a PR, plus each node's artifacts and logs |

The platform is Go, MySQL, Docker and a web workbench. LoopForge Local (`loopforge-cli`) is
planned for sunset. The default install listens on all interfaces and is meant for a trusted
team: the Docker socket is not an untrusted multi-tenant boundary.

Core objects: requirement/issue, LOOP, role, run, workspace, human gate, delivery (PR/MR),
knowledge connector, RSI evolution.

A conversation workspace is an environment, not a checkout. The Main Bot opens it only when
the task needs to read or change code. The directory starts empty; the agent clones, branches,
commits and opens the PR itself. Git credentials are injected for the speaker of that turn
and kept out of the prompt. Role sub-agents cannot open a workspace, write memory, or send
the final reply. LOOP runs freeze the graph and the sandbox snapshot, so a later edit does
not change a run already going. An agent or script reports a gate as `pass`, `rework`,
`fail` or `human` through `submit_gate_result`, not as free text. Inside the sandbox, file
edits and tests run without a card; `git push`, opening a PR and other writes outside the
sandbox follow the conversation's approval mode. LoopForge's own docs call that a guard
against mistakes, not a security boundary.

Mature in the checkout: Main Bot plus conversation workspaces, the LOOP designer and engine,
ten CLIs, Docker and native sandboxes, runners, human gates, conditional routing, sub-LOOPs,
static preview, GitHub delivery, MCP, user knowledge connectors, the RSI workbench, token
cost, scheduled tasks, SkillHub, and WeCom / Feishu / DingTalk protocol code. Planned or
thin: Local sunset, preview beyond static sites, RSI replay of flows that touch Git or
scripts, leftover knowledge-base compatibility, and live coverage of paid CLIs, external
knowledge and enterprise notifications. Deprecated: role-group collaboration, the `local`
sandbox type, node-level sandbox config, and the `command` node type.

## What Codync already has

Codync already covers the personal half of that picture. The comparison below is against
current feature pages and code, not against LoopForge's product shape.

| Area | Codync today | Closest LoopForge piece |
|---|---|---|
| Chat and long work | Bot chat, event box, threads, plan threads, watchdog, `tell_thread`, `steer_task` ([work](../features/work.md), [plan threads](plan-threads.md), [super-agent lessons](superagent-lessons.md)) | Main Bot chat, pause / steer / takeover of a LOOP |
| Repeatable flows | Workflows: canvas plus script, approval nodes, a frozen `graph_json` on the run, retry of a failed step, version history ([workflows](../features/workflows.md), [design](../design/workflows.md)) | LOOP engine |
| Recurring work | Routines and follow-ups, kept apart from workflows ([routines](../features/routines.md), [follow-ups](../features/follow-ups.md)) | AI scheduled tasks |
| Identity and settings | A bot's name, description, agent, model, mode, login profile, fallback; project agent settings; skills and connectors ([marketplace](../features/marketplace.md), [project agent settings](../features/project-agent-settings.md)) | Reusable roles |
| Where work runs | Bot folder, git worktree, OS sandbox for plan / `/side` / outside-app threads, cloud computers ([bot workspaces](../features/bot-workspaces.md), [sandbox](../features/codync-sandbox.md), [Codync Cloud](codync-cloud.md)) | Conversation workspace |
| Human wait | Approval and choice cards, thread `needsYou`, workflow Approve / Reject ([permissions](../architecture/permissions.md)) | 「待我确认」 |
| Result | Thread pull-request state from the user's own `gh`, artifacts and the Library, host-run dev servers ([work](../features/work.md#pull-requests), [artifacts](../features/artifacts.md), [dev servers](../features/dev-servers.md)) | Requirement-to-PR tracking, preview |
| Continuity | Memory, dreaming, usage windows and brakes ([context and memory](../features/context-and-memory.md), [usage limits](../features/usage-limits.md)) | Main Bot memory, token cost |
| Outside reach | MCP access, cloud assistants, Shortcuts, share to a bot ([MCP access](../features/mcp-access.md), [cloud assistants](../features/cloud-assistants.md)) | Platform MCP, IM channels |
| Composer | Queued messages and Send now ([composer](../guides/composer.md#queued-messages)) | Queue and steer |

Gaps that LoopForge has as product surface, and Codync does not: Docker conversation
workspaces, a reusable role library, a requirement board, a dedicated approvals inbox,
workflow script / sub-workflow / preview nodes, pause and resume of a run already going,
a token-cost ledger per task or run, a knowledge center, asset evolution, and IM as a
chat channel. Several of those already have a Codync equivalent in another shape: a role
is a bot plus project settings; a workspace is a folder, a worktree, the sandbox or a
cloud computer; preview is an artifact or a local port; steer is Send now or `tell_thread`.

Workflow facts that bound any later change:

- Node kinds today are trigger, prompt, agent, condition, approval, output, and canvas-only
  text, note and shape (`host/src/workflows/model.rs`). There is no script, sub-workflow
  or preview node.
- A run stores a snapshot of the graph (`host/src/workflows/run.rs`). A save changes the
  next run.
- Pausing a workflow stops the next schedule or webhook. The open run finishes
  ([workflows](../features/workflows.md)). `stopWorkflowRun` ends a run; `retryWorkflowStep`
  retries a failed step (`host/src/api/workflows.rs`).
- Rejecting an approval stops the run. The phone views workflows and answers approvals; it
  does not pause, retry or edit.
- The design already leaves out a phone canvas, a model node, a script calling another
  workflow, a token budget, and a worktree per step ([design](../design/workflows.md#this-version-and-later)).

## What not to take

Codync does not become a second LoopForge. These stay out:

- Team projects, members, password accounts, a requirement board, and engineering-efficiency
  reports. Multiplayer AI is roadmap stage 3, after stages 1 and 2.
- Conversation workspaces that drive the host Docker socket. Codync's isolation is the OS
  sandbox, a worktree, and a cloud computer the user owns.
- WeCom, Feishu and DingTalk as chat channels. The phone, cloud assistants, Shortcuts and
  share-to-a-bot already reach a bot.
- LoopForge Local's Classic workflows and hook installs. Codync does not reintroduce hooks.
- RSI that rewrites a role prompt and rolls it out. That spends tokens on automatic prompt
  edits and fights [guide, don't fence](../architecture/overview.md#guide-agents-dont-fence-them).
- Expanding multi-computer or multiplayer features to match LoopForge. The product still
  targets one computer unless asked.
- Using LoopForge as Codync's execution backend. The runtimes, accounts and sandbox models
  differ; borrowing a mechanism costs less than integrating the platform.

A reusable role library is also out for now. In Codync a role is a bot: one identity, one
folder, one relationship. Thread settings already let a worker use another agent or model.

## Proposed borrowings

Each item is a proposal. Building one is a later change, with its own worktree, pull request
and after-code-change walk. Host owns the logic; every client that shows the surface changes
in the same release. New feature use gets PostHog events. User-visible copy updates the
manual.

### P0: personal flow and remote control

#### 1. Pause, resume and send a workflow run back

LoopForge pauses a LOOP without destroying its workspace, and a human gate can pass, rerun
with more context, or reject to a named earlier step. Codync can stop a run and retry a
failed step. Pausing the workflow only blocks the next trigger.

Proposal: add Pause and Resume on an open run, keeping the frozen graph and the steps
already done. An approval reject may name an earlier step to redo, instead of only failing
the run. Desktop and the terminal pause and resume; the phone keeps Approve / Reject and
gains no canvas. A paused run survives a host restart.

Where: `host/src/workflows/`, `host/src/api/workflows.rs`, the desktop run page, the phone
run page, the terminal workflow views. Docs: [workflows](../features/workflows.md),
[the design](../design/workflows.md).

Done when: a person can pause a run that is waiting on an agent or an approval, resume it,
and send a rejected approval back to a chosen earlier step; a schedule still does not start
a paused workflow; the four clients show the same run state.

#### 2. A structured gate result

LoopForge agents call `submit_gate_result` with `pass`, `rework`, `fail` or `human`, plus
findings and an optional route. Codync workflow conditions match text, and an agent step's
output is the bot's reply.

Proposal: give a workflow agent step a host tool that records that structured result.
A later condition can read it. Text matching stays for ordinary output. Prompt text the
host adds uses [prompt format](../architecture/prompt-format.md). This is a better next
step than a model node, which the workflow design already defers.

Where: `host/src/workflows/`, the workflows MCP tools, the agent-step prompt.

Done when: an agent step can submit a gate result; a condition can branch on it; a missing
or invalid result fails the step with a reason the run page shows; free-text replies still
flow to the next step when no gate is asked for.

#### 3. One Needs you list

LoopForge gathers every waiting gate in 「待我确认」. Codync approvals sit on chat cards,
thread `needsYou`, and the workflow run page.

Proposal: keep those cards where they are. Add one list, on every client, of what currently
needs the user: a bot card, a thread card, a workflow approval. Opening a row returns to
that card. This is a view over host state, not a new team inbox.

Where: host aggregation of existing `needsYou` and open workflow approvals; desktop, iPhone,
Android and terminal.

Done when: every open approval, choice, sign-in wait and workflow approval appears once in
the list; answering it removes the row; a client that cannot act still opens the right
place.

#### 4. Fewer cards inside a sandbox, after the Bot Sandbox exists

LoopForge runs edits and tests inside the sandbox with no card, and asks only for writes
that leave the sandbox. Codync permission follows the bot mode and any ceiling. The OS
sandbox today holds plan threads, `/side` and outside-app threads; the per-bot Sandbox
field is still [the sandbox plan](codync-sandbox.md) items 3a and 3b.

Proposal: do not add a second permission system that classifies shell commands. After the
Bot Sandbox field ships, consider treating in-sandbox work as already held by the OS, and
keep cards for writes that leave that boundary. LoopForge's own warning stands: command
classification is a guard against mistakes, not a security boundary.

Where: follows [Codync sandbox](../features/codync-sandbox.md) and
[permissions](../architecture/permissions.md). No work starts from this page.

Done when: the sandbox plan's 3a (and 3b, if the network card is in) has landed, and a
later design says which writes still need a card.

#### 5. Make the task-to-PR result easier to read

LoopForge attaches a PR opened from chat or a LOOP back to the requirement and tracks the
merge. Codync already ties a thread to a GitHub pull request and shows state, checks and
review ([work](../features/work.md#pull-requests)).

Proposal: no requirement board. Stage 1 acceptance needs the user to see which pull request
this task opened, whether it merged, and why a lookup failed. GitLab waits until someone
asks for it.

Where: `host/src/chat/work/pull.rs` and the thread header on each client.

Done when: the stage 1 walk can open a coding task, inspect the pull request from any
client, and tell merged from still open, including the failure when `gh` is missing or
signed out.

### P1: workflow strength, inside the current design

#### 6. A script node

LoopForge runs build, test and lint as deterministic script steps. A Codync workflow can
be a script as a whole; the canvas has no script node.

Proposal: add a script node the host runs, whose text output feeds the next step. The
existing boa replay stays for a workflow that is only a script. A script node is a step
on the graph, with the same timeout and isolation questions the current replay already
answers.

Where: `host/src/workflows/model.rs` and the walk, the desktop canvas, the terminal
outline, the phone step list.

Done when: a graph can run a script node without calling a bot; a failing script fails
the step; the phone can view the step and its result.

#### 7. A few personal delivery templates

LoopForge ships read-only backend, frontend, bug-fix and product-plan LOOPs. Proposal:
ship a small set of read-only Codync workflow templates (fix a bug, make a change, write
a plan). Copying one makes an ordinary workflow the user can edit. No template market.

Done when: a new workflow can start from a template; the copy is independent; templates
themselves stay read-only.

#### 8. Rerun from a chosen step, and show that step's result

LoopForge's run page shows node state, traces, logs and artifacts, and can retry or rerun
from any node. Codync has run history and retry of a failed step.

Proposal: allow rerunning from a chosen step onward, and open that step's report or
artifact from the run. Sub-workflows stay deferred, as the design already says.

Done when: a finished or failed run can start again from one step without editing the
graph; later steps of that rerun replace the old ones; earlier steps stay.

#### 9. Preview through artifacts and ports

LoopForge archives a static site and can start front-end and back-end services in a
conversation workspace. Codync already has artifacts and [dev servers](../features/dev-servers.md).

Proposal: when a thread or workflow run ends, put the local ports and artifacts it
produced on the task or run result. A static-site preview node waits until a run port
can carry more than text.

Done when: a task that started a dev server or published an artifact shows those on the
result the user inspects, on every client.

### P2: useful, not ahead of the roadmap

#### 10. A read-only token ledger

LoopForge prefers a reported cost, never treats unknown as zero, prices input, output and
cache separately, and diffs a CLI's cumulative usage. Codync's Usage screens show plan
windows, not spend per task. Workflows have no token budget.

Proposal: a read-only ledger of tokens and cost the agent already reported, grouped by
bot, thread and workflow run. Unknown stays unknown. No hard budget cap. The host still
calls no provider API with an agent login, Cursor's dashboard excepted
([usage limits](../features/usage-limits.md)).

Done when: a finished thread or run can show reported tokens and cost, or say the agent
reported none; Usage limits stay the plan-window view.

#### 11. Knowledge as connectors

LoopForge connects Obsidian, Notion, SiYuan, Feishu, WeKnora and a generic MCP, and gives
the agent a short-lived read-only proxy token. Codync already has memory, project
instruction files, and MCP connectors.

Proposal: add common note sources as ordinary connectors, with secrets kept out of the
prompt. No team knowledge center.

Done when: a bot can search a connected note source the user turned on, and the
connector's credential never appears in the transcript.

#### 12. A workspace on a cloud computer

LoopForge opens a workspace only when the task needs the repository; the directory starts
empty and the agent clones. Codync cloud computers already run the host, and
[cloud agent infra](cloud-agent-infra.md) still lists how a repository gets there and how
the result is inspected as open questions.

Proposal: take "a workspace is an environment, not a checkout" into that plan: a project
directory on the cloud computer, clone, pull request, result back to the phone. No Docker
conversation workspace.

Done when: that plan's stage 1 flow on a cloud computer can name the project, run the
task, and inspect the result from another device.

#### 13. An observation window for managed CLI installs

LoopForge's `internal/managedcli/` checks integrity and waits before taking a fresh
release. Codync installs agents from the CLI's own installer or npm
(`host/crates/agent/src/backends.rs`).

Proposal: first measure whether Codync's current install path already pins or verifies.
Only then decide whether a delay or checksum is worth adding. No change until that
reading is written down.

## Relation to plans already open

| This page | Existing plan |
|---|---|
| Item 4, sandbox cards | [Codync sandbox](codync-sandbox.md), [outside sources](external-sandbox.md) |
| Item 5, task result | [Personal agent](personal-agent-experience.md) stage 1 acceptance |
| Items 1, 2, 6, 7, 8, 9 | [Workflows](../features/workflows.md), [the design](../design/workflows.md) |
| Item 10, ledger | [Usage limits](../features/usage-limits.md); workflows still have no token budget |
| Item 12, cloud workspace | [Cloud agent infra](cloud-agent-infra.md), [Codync Cloud](codync-cloud.md) |
| Watchdog, `tell_thread`, recall | Already taken from [super-agent lessons](superagent-lessons.md) |

## Suggested order, if any of this is built

This page only proposes. If a later change picks items up, one item per change, in this
order:

1. Needs you list
2. Workflow pause, resume and send-back
3. Structured gate result
4. Script node and personal templates
5. Task result: pull request, port, artifact
6. Read-only token ledger
7. Knowledge connectors, and the cloud workspace inside the cloud agent infra plan

Sandbox card policy waits on the Bot Sandbox field. CLI install policy waits on the
measurement in item 13.

## Open decisions

These need the maintainer before any item is built:

- Which P0 item, if any, goes first.
- Whether a workflow approval reject may send work back, or still only stops the run.
- Whether the Needs you list is a new screen or a section of an existing one.
- Whether token cost belongs on Usage, on a thread, or on both.
- Whether knowledge connectors are in scope before stage 1 acceptance is walked.
