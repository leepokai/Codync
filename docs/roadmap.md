---
description: Read before you choose what to build next, or when you ask whether something fits the product's direction.
---

# Roadmap

Direction agreed with the owner: **personal agent first, multiplayer AI later**, 2026-11-13. Reviewed 2026-12-04:
the owner's next design and optimization focus is **cloud agent infra** ([track 4](#4-cloud-agent-infra)).
The stages define product priorities; the four technical tracks support them continuously.
These are goals and acceptance criteria, not claims of shipped behavior or commitments to release dates.

Detailed plans live in [plans/](plans/); current behavior lives in [features/](features/).
Move completed plans to [archive/](archive/README.md) and update corresponding feature docs.
Each stage and track below lists what has landed since the last review (with the feature page that describes it),
what is in progress and what is next.

## Contents

- [Product stages](#product-stages)
- [Four continuous technical tracks](#four-continuous-technical-tracks)
- [Maintenance and execution](#maintenance-and-execution)

## Product stages

### 1. Personal agent: daily tasks and project work

Make one person's everyday agent useful and dependable. The immediate milestone is:

**Daily conversation → select a project → execute a coding task → inspect the result → return to daily conversation.**

- Bot-based work retains the bot's identity, personal preferences, conversations and routines.
- Project-based work makes the computer, repository, working directory, task context, execution state and results explicit.
- Personal preferences can carry across tasks; project knowledge, permissions and execution context have clear boundaries.
- Entering a project task must not silently reconfigure unrelated conversations or routines.
- Starting, cancelling, recovering and understanding a failed task are part of the experience.

Done when: a user completes this flow without recreating a bot or accidentally mixing project contexts, with consistent
behavior on desktop, iPhone, Android and terminal. See the [personal agent integration plan](plans/personal-agent-experience.md).

Landed since 2026-11-13 (on `dev`; the plan holds the acceptance evidence):

- A bot lives in its own folder and sends work to its projects ([bot workspaces](features/bot-workspaces.md),
  [bots, projects and threads](archive/bots-projects-threads.md)); its chat reads its default project's agent settings
  ([project agent settings](features/project-agent-settings.md)).
- Long work runs as tasks taken by the bot's threads, so the chat stays free; threads can also start without a bot,
  carry files, show their pull request, and report back ([work](features/work.md), [event box](archive/event-box.md)).
- Recovery: bots, long turns and thread tasks keep working through a host restart
  ([agent shim](architecture/agent-shim.md)); a watchdog catches stuck tasks; [rewind](features/rewind.md) takes a
  chat back to one of the user's messages.
- Continuity across agents: [fallbacks](features/agent-fallback.md) carry a turn on when an agent runs out of usage,
  switching agent or [login profile](features/login-profiles.md) carries the conversation over.

In progress: the plan's audit and design (step A) is answered by threads and projects
([bots, projects and threads](archive/bots-projects-threads.md)).
Next: walk the acceptance scenarios end to end on every client and record the evidence in the plan; then step C
(harden across the agent capability matrix).

### 2. Personal agent across computers

Make the same person's local computers, remote computers and cloud computers understandable execution destinations.
Build on the existing network and cloud paths.

- Make destination and handoff explicit, including the context and access the receiving agent gets.
- Keep status and results understandable through disconnection, reconnect, timeout and remote failure.
- Validate communication between supported coding agents before expanding the agent list.
- Make cloud lifecycle management support the same personal workflows.

Done when: a user sends a task to another computer they own and can track where it runs, its result and failure reason.
Validate on two real hosts. This does not promise transparent migration of a live ACP session or automatic sharing of
all memory and credentials.

Landed since 2026-11-13: new threads pick their computer; coding agent sessions and cloud assistants get a Network
address and mailbox; one access rules table covers cloud assistants, sessions, apps and computers
([codync-network](features/codync-network.md), [cloud assistants](features/cloud-assistants.md),
[MCP access](features/mcp-access.md)); a cloud computer can be started from the phone's first setup.
Next: the cloud computer as a first-class destination for the stage 1 flow, through
[cloud agent infra](#4-cloud-agent-infra); two-host acceptance runs.

### 3. Multiplayer AI

After personal workflows and cross-computer boundaries are dependable, define shared agents and projects,
membership, permissions, collaborative tasks and attributable activity.

Entry condition: stages 1 and 2 pass their acceptance scenarios, including context boundaries and recovery.
Detailed multiplayer behavior and acceptance criteria need a separate design before implementation. Existing
collaboration remains maintained throughout; this ordering governs new product expansion. Not started.

## Four continuous technical tracks

### 1. ACP compatibility and agent process management

Goal: supported agents execute tasks reliably throughout their lifecycle.

- Cover launch, authentication failure, session resume, cancellation, crash recovery, process cleanup and host restart.
- Define ownership and lifecycle for task processes and background programs so cancellation and recovery are predictable.
- Maintain common conformance scenarios with capability-specific expectations for each supported adapter/version.
- Record upstream defects, workarounds and removal conditions; recheck when adapters change and before release.

Acceptance: supported lifecycle scenarios pass, unsupported capabilities are explicit, failures reach the user,
and every workaround has a documented reason and removal condition.

Landed since 2026-11-13: agents run under a shim and outlive a host restart ([agent shim](architecture/agent-shim.md));
typed agent events and ACP elicitation in [codync-agent](features/codync-agent.md); background programs end with
their thread ([work](features/work.md), [dev servers](features/dev-servers.md)); agent installs run in the
background; the idle stop follows the prompt cache ([plan](plans/idle-and-prompt-cache.md), partly built).
Next: the rest of the idle stop plan; a conformance run per adapter before each release.

References: [conversation runtime](architecture/conversation-runtime.md),
[upstream agent bugs](upstream-agents/README.md), [dev servers](features/dev-servers.md).

### 2. Agent memory

Goal: useful continuity with understandable personal, bot and project boundaries.

- Define what carries from daily work to a project, what stays scoped to that project, and how users inspect or forget it.
- Benchmark recall, wrong or stale recall, tokens added, latency and growth after repeated consolidation.
- Include cross-project leakage and forgotten information returning in acceptance scenarios.

Acceptance: repeatable fixtures support memory decisions; switching work contexts preserves relevant preferences
without exposing unrelated project knowledge. Storage and harness details remain in their authoritative docs.

Landed since 2026-11-13: every bot uses the shared memory layer ("yours") unless the user turns it off; the prompt Codync adds
was trimmed; compaction size is set from the model panel ([context and memory](features/context-and-memory.md)); Codync's memory
can go off beside the harness's own, remembering the person is a switch, and dreaming's agent, model rule, quiet time and batch
are the user's (2.58.3, [harness memory](archive/harness-memory.md)).
Next: the repeatable memory fixtures.

References: [context and memory](features/context-and-memory.md), [bot memory](design/bot-memory.md),
[harness memory](archive/harness-memory.md).

### 3. Agent network and coding agent support

Goal: reliable exchange between agents on the user's computers, with more agents added when they can be maintained.

- Prioritize open network work that blocks personal cross-computer workflows.
- Test request, reply, timeout, refusal, reconnect and prohibited operations across supported agent combinations.
- Distinguish transport delivery from task acceptance and completion; document retry and duplicate behavior.
- Add agents based on user needs, demonstrated compatibility and ongoing maintenance cost.

Acceptance: documented supported combinations pass two-host scenarios and expose actionable failure states.

Landed since 2026-11-13: coding agent sessions on the Network (address, mailbox, letters through their hooks);
cloud assistant addresses and mailboxes, stages A to C ([plan](plans/cloud-assistant-addresses.md)); relayed replies
survive a host restart and arrive once; MCP access for outside apps ([MCP access](features/mcp-access.md)).
Open: cloud assistant cleanup (D), whose removal of old names can start and whose `read_replies` waits on its use. Next: the open packages of
[remaining network work](plans/codync-network-next.md) that block stage 2.

References: [codync-network](features/codync-network.md), [remaining network work](plans/codync-network-next.md),
[bot collaboration](features/bot-collaboration.md).

### 4. Cloud agent infra

Goal: a coding agent runs in the cloud as dependably as on the user's own computer, is there when no local computer
runs, costs little while idle, and fails in ways the user understands and recovers from.

This track replaces "agent cloud sandbox management" (2026-12-04) and widens it from the sandbox's lifecycle to the
whole path a cloud agent depends on. It stays a technical track rather than a stage: it carries the stage 1 flow onto
cloud computers and makes them one destination of stage 2, so the product order does not change.

- **Execution destination**: a cloud computer as an explicit place to run a thread or task, with its project there
  and its result inspectable from any device.
- **Provisioning and lifecycle**: create, claim, sleep, wake, back up, restore and delete as a recorded state machine
  that resumes or rolls back, never leaving an orphaned machine or bill.
- **Cost and idle shutdown**: what keeps a computer awake, wake latency, the provider's start limits, visible cost.
- **Agents in the cloud**: installs and updates in the agent user's home, headless sign-in, sign-ins that survive
  sleep and restore.
- **Secrets and vault**: close the keeper's open follow-ups, MFA for accounts with a cloud computer, encryption at rest.
- **Reachability**: wake on every path (devices, mailbox, webhooks, cloud assistants, network peers), quick reconnect,
  clear asleep/waking/unreachable states.
- **Observability**: outcome and duration of each operation, failure categories, a fleet view; never content.
- **Update channel**: staged rollout with a health check and rollback; dev computers on the dev release channel.
- **Reliability and recovery**: durable work across sleep, provider outages, expired snapshots and failed updates.
- **Providers**: another adapter only after the above works on Boat and a concrete need asks for it.

Exists today: bring-your-own-cloud on Boat and InstaBox (released in 2.43.1) E2B (2.59.0, with machines already in the
provider account added as they are: [providers](features/codync-cloud/providers.md)) and boxd (2026-12-25), the host's own idle decision with
relay wakes, day-10 backups and restore, the keeper with proxied secrets, cloud-owned soft and hard updates, `cloud_*`
analytics events, and isolated cloud e2e runs ([Codync Cloud](features/codync-cloud.md),
[cloud computer testing](guides/cloud-computer-testing.md)). Since 2026-11-13: step-by-step setup in one sheet and a
cloud computer started from the phone's first setup. Open design questions (workspace model, idle definition, wake
budget, headless sign-in, host isolation from agents, operation state, rollout, fleet health) and the detail are in
the [cloud agent infra plan](plans/cloud-agent-infra.md) (proposed).

Acceptance: from a phone with no other computer, a user provisions a cloud computer, signs into an agent, runs the
stage 1 flow on a project there and inspects the result from another device; the computer sleeps and wakes for a
device, a message, a routine and a cloud assistant within the agreed latency; a failed provision, wake, update or
restore ends in a visible state with a recovery path and no orphaned machine; sign-ins, projects and memory survive
sleep, a restore and an update; agents can't read proxied secrets; each operation has an outcome and duration in
analytics.

References: [cloud agent infra plan](plans/cloud-agent-infra.md), [Codync Cloud](features/codync-cloud.md) (what is
built; its [plan](plans/codync-cloud.md) has the remaining delivery work), [remote relay](reference/remote-relay.md). Codync remains free;
users bring their own provider account. Cloud changes follow the
[manual deployment rules](guides/environments-and-deployment.md#releasing-cloud-changes).

## Maintenance and execution

Issue and PR maintenance runs throughout every stage, following the
[roadmap maintenance guide](guides/roadmap-maintenance.md) and existing [issue and PR review](guides/issue-pr-review.md).

Focus on one product milestone at a time. Fix serious reliability regressions as they arise; choose technical work
by the milestone it enables. Stage 1 started with ACP/process reliability and memory/context boundaries; its
acceptance walk is what remains. The design and optimization focus from 2026-12-04 is
[cloud agent infra](#4-cloud-agent-infra), which carries the stage 1 flow onto cloud computers and opens stage 2.
Product logic remains in the host under the [ownership rules](architecture/overview.md#host-owns-the-logic).

Review this roadmap at milestone completion and when user evidence changes priorities. Do not infer completion from
a merged PR alone: record release and acceptance evidence in the detailed plan.
