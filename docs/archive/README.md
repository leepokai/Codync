---
description: Read when you look for the history of a decision, to find the old plan or audit and what replaced it. Nothing here is current.
---

# Archived plans and audits

These documents retain decisions and observations from before the current refactors. They are **historical records**, not current implementation instructions, deployment status, or open-bug lists.

## Plans

Every plan that was built or dropped, kept for its decisions and their reasons ([how a plan gets here](../guides/writing-docs/plans.md#finish-or-drop-one)).

<!-- plans: written by node tools/docs-plans.mjs --index -->

### Built

| Plan | Updated | How it works now |
|---|---|---|
| [Standalone workflow core](workflow-crate.md) | 2027-01-01 | [Rust crate boundaries](../architecture/rust-crates.md) describes the portable engine and the host’s responsibilities. |
| [Workflow canvas run panel](workflow-run-panel.md) | 2027-01-01 | [Workflow run steps and activity](../features/workflows.md#what-a-run-does). |
| [A bot's own browser](bot-browser.md) | 2026-12-31 | [a bot's own browser](../features/bot-browser.md), with what was measured first, the whole design, its security and its limits. |
| [Working on other computers, and groups across computers](remote-computers-and-groups.md) | 2026-12-31 | [remote computers](../features/remote-computers.md) and [groups across computers](../features/groups-across-computers.md), with [files in such a group](../features/group-files.md). |
| [Preview a workflow and read its script](workflow-preview.md) | 2026-12-31 | [Workflows](../features/workflows.md) describes script previews and editing. |
| [Review the agent MCP switch](agent-mcp-review.md) | 2026-12-30 | [Agent MCP settings](../features/marketplace/agent-mcp.md) explain the selected agent's limitations on all four clients. |
| [Browser sessions across computers](browser-sessions.md) | 2026-12-30 | [Browser sessions](../features/bot-browser.md) describes controls, isolation and recovery. |
| [Agent sessions: a mailbox per coding agent's session](agent-sessions.md) | 2026-12-28 | [coding agents' sessions](../features/codync-network.md#coding-agents-sessions). |
| [Bots, projects and threads](bots-projects-threads.md) | 2026-12-28 | [work](../features/work.md) ([where a thread works](../features/work.md#where-a-thread-works), [how its session begins](../features/work.md#how-a-threads-session-begins)) and [bot workspaces](../features/bot-workspaces.md); how it all fits: [bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work). |
| [Codync Cloud: providers](codync-cloud-providers.md) | 2026-12-28 | [Codync Cloud: providers](../features/codync-cloud/providers.md) and [boxd](../features/codync-cloud/boxd.md) say how each works today and how to add another. |
| [Warm patch and rebase](cold-rebase.md) | 2026-12-28 | [agent prompt and cache](../architecture/agent-prompt-and-cache.md), with [how each change reaches a session](../features/context-and-memory/changes-in-a-session.md), [how long a cache lasts](../features/context-and-memory/cache-lifetime.md) and [what agents do by themselves while idle](../features/context-and-memory/agents-own-settings.md). |
| [Error tracking detail](error-tracking-detail.md) | 2026-12-28 | [usage analytics](../features/analytics.md#error-tracking) says what a report carries, [iPhone crash tracing](../guides/iphone-crash-tracing.md) how to read an iPhone's. |
| [Event box](event-box.md) | 2026-12-28 | [work](../features/work.md), with [how it shows in the apps](../features/work/in-the-apps.md); how it fits with the chat, groups and locks: [bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work). |
| [Harness memory](harness-memory.md) | 2026-12-28 | [context and memory](../features/context-and-memory.md#memory-hostsrcchatmemory-crate-hostcratesmemory). |
| [Plan threads](plan-threads.md) | 2026-12-28 | [plan threads](../features/plan-threads.md), with [what holds one read only](../features/plan-threads/read-only.md) and [the host's side](../features/plan-threads/host.md). |
| [Require sign-in](require-sign-in.md) | 2026-12-28 | [connections and accounts](../architecture/connections.md), and [sign-in and pairing](../architecture/connections/sign-in-and-pairing.md) for how the code does it. |
| [Roster sections](roster-sections.md) | 2026-12-28 | [bot order](../features/computer-order.md#bot-order), and [one list across computers](../features/computer-order.md#one-list-across-computers) for a section that several computers have. |
| [Learning from DeepSeek's Super-agent](superagent-lessons.md) | 2026-12-28 | [work](../features/work.md): the [watchdog](../features/work.md#watchdog), its [tools](../features/work.md#tools-on-the-chat-mcp-server) and [Thread settings](../features/work.md#thread-settings). `tell_thread` and `steer_task`'s `replace`, named below, became `send_message` and [`update_task`](../features/work/updates.md). |
| [Thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md) | 2026-12-28 | [phases and whose move it is](../features/work.md#phases-and-whose-move-it-is); what a thread and its chat say to each other: [conversations](../features/conversations.md). |
| [Trust domains](trust-domains.md) | 2026-12-28 | [message levels](../architecture/permissions.md#message-levels), [message fields](../architecture/permissions/message-fields.md), [access rules](../features/codync-network.md#access-rules) and [conversations](../features/conversations.md). |
| [Voice calls owned by the host](voice-architecture.md) | 2026-12-28 | [voice call](../features/voice-call.md#the-call-on-the-host), on the host, in the clients' engines and outside the app. |
| [Voice call transcripts](voice-call-transcripts.md) | 2026-12-28 | [the call on the host](../features/voice-call.md#the-call-on-the-host). Stage 1 of [voice calls owned by the host](voice-architecture.md) built this, with the host keeping the transcript instead of each client. |

### Dropped

| Plan | Updated | When to read it |
|---|---|---|
| [CallKit for voice calls](callkit.md) | 2026-12-28 | Read before you bring CallKit back to the iPhone's voice calls, or when you ask why it was taken out. |
| [Codync Cloud: versions and updates](codync-cloud-updates.md) | 2026-12-28 | Read when you ask why a cloud computer doesn't simply follow the latest host release. A design that was not adopted. |
| [Threads, kept for the team plan](threads-for-teams.md) | 2026-12-28 | Read before you bring reply threads back for teams: what they were, why they went and where their code is. |

<!-- /plans -->

## Dated records

| Record | Date | Current replacement |
|---|---|---|
| [Cloudflare account/device plan](cloudflare-account-device-plan-2026-09-25.md) | 2026-09-25 | [Architecture](../architecture/overview.md), [protocol](../reference/remote-relay.md), [environments](../guides/environments-and-deployment.md) |
| [Bot/computer/SSH plan](bot-computer-ssh-plan-2026-09-25.md) | 2026-09-25 | [Accounts and SSH](../guides/accounts-and-ssh.md), [file structure](../architecture/file-structure.md) |
| [UI audit](ui-audit-2026-09-25.md) | 2026-09-25 | [UI conventions](../design/ui-conventions.md), [widgets](../design/mobile-widgets.md) |
| [SwiftUI Mac chat](macos-chat-swiftui-2026-10-05.md) | 2026-10-05 | [Desktop app](../architecture/desktop-app.md) |
| [UI and device access: the task ledger](ui-and-device-access-2026-10-22.md) | 2026-10-22 | [UI conventions](../design/ui-conventions.md), [devices and access](../architecture/connections/sign-in-and-pairing.md) |
| [Background tasks: the first design](background-tasks-plan-2026-11-15.md) | 2026-11-15 | [The event box](event-box.md), [background tasks](../features/work.md) |

Do not interpret old “not implemented” statements, delegation assignments, version numbers or test reports as the state of the current checkout. Reassess an audit finding against source before turning it into work.

- [Widget verification record, 2026-09-26](mobile-widgets-verification-2026-09-26.md): historical observations and remaining system integration checks.
