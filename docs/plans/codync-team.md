---
description: Read before designing shared projects, human membership or approvals across Codync accounts.
status: proposed
updated: 2026-12-30
---

# Codync Team

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Starting point](#starting-point)
- [Walkthrough](#walkthrough)
- [Authority](#authority)
- [Enforcement and isolation](#enforcement-and-isolation)
- [Ordering and recovery](#ordering-and-recovery)
- [Rollout and proof](#rollout-and-proof)

## Goal

Two people with separate accounts can work with one dedicated bot on one shared project.
A member asks for a checkout fix. Both see who asked, the patch and checks. Only the owner can
authorize opening a pull request. Removing the member blocks the next read or action, including
from an already connected phone. Neither person grants access to their personal computer.

## Decided

- 2026-12-30: Limit the first release to project permissions and tenant isolation on
  customer-provided sandboxes (BYOS). Why: the customer controls compute, model access and
  provider spending. Codync checks access without operating a compute fleet.

## Parts

| Part | State | Pull request |
|---|---|---|
| Account membership, invitations and a team switcher with no execution rights | open | |
| Bind a customer sandbox, issue restricted grants and prove revocation | open | |
| Shared timeline, task attribution, progress and cancellation across clients | open | |
| Owner review, one-use publication and recovery after interrupted requests | open | |
| Owner transfer, retention controls and release checks with two accounts | open | |

## Open decisions

- What is shared? Start with one project per team. Every accepted member can read its full shared history, disclosed before inviting. Separate sensitive work into another project boundary.
- Who can approve? Start with one owner. Add delegated reviewers only if waiting for that person becomes a recurring problem.
- Should a team be able to run its own Codync control plane for free? This is an option,
  separate from bringing a sandbox. A self-hosted team would operate identity, upgrades,
  backups and recovery. Decide supported versions, support scope and notification delivery
  before offering it. Require identical isolation and revocation checks in either deployment.
- If Codync operates the control plane, count accepted members or monthly active people?
  Measure both during the pilot without billing. Exclude invitations, bots and duplicate
  devices. Keep provider invoices separate. Never borrow personal subscriptions.
- Is a read-only guest needed? First measure how often reviewers need one result without
  the whole history. A shared conversation can expose prior tool output. Prefer a scoped,
  reviewed snapshot before adding per-conversation roles.
- How long should records last? Try 30 days for security events in a pilot. Decide shared content retention, export and deletion rules before inviting real users.

## Not doing

- Managed compute, pooled model credits or provider billing. Defer SSO, directory sync and custom policies until a pilot shows a need.
- Sharing an account, a personal bot or a raw host pairing. Each would expose unrelated resources.
- Human direct messages, public invite links, nested replies, multiple projects per team or custom roles. Existing quote replies suffice for the pilot.
- Arbitrary terminal, browser takeover, desktop control, deployments, merges or recurring jobs. A bounded pull request is the only publication in the pilot.

## Starting point

[Connections](../architecture/connections.md) associates a computer with an account.
[Networks](../features/codync-network.md) connect computers. The
[team tools](../features/bot-collaboration.md) coordinate bots and
[group replies](../features/groups-and-replies.md) preserve conversational context.
None of these supplies a human project grant. Reuse the visual conventions for
[approval cards](../features/chat-messages/approval-cards.md), with a new authorization path.
Keep [reply threads](threads-for-teams.md) separate from a task's execution thread.
Everything below is proposed.

## Walkthrough

1. Lin switches from Personal to Studio, selects Store and connects a customer sandbox.
   Show the repository, branch, team bot, provider account label, history visibility and disabled capabilities.
   The project owns its bot, work and integration grants. Account-owned devices stay personal.
2. Lin invites Jo by verified account. Cloud records a single-use, revocable invitation bound to
   recipient, project and role, expiring after 24 hours. Store a digest of the random token.
   Show only the inviter, scope and expiration before acceptance. Verify the signed-in account
   and consume atomically. Reject replay, expiry, revoked invites and mismatched accounts.
   List pending invitations separately. Resending invalidates the previous link atomically.
   A recipient creating an account must return to the same invitation and confirm its scope.
   A copied project link never grants access.
3. Jo joins, asks Patch to fix a double checkout and sees the task appear in Studio.
   Lin can open that same task from a phone. Show author, bot, current state, last update and
   who stopped or answered it. A comment is distinct from a task. Quote a message to clarify it.
4. Both see a patch and a request to open a PR. Show the exact destination, diff revision,
   checks and external effect. Jo sees who must decide. Lin can refuse with a reason or approve
   once. Refusal leaves a draft and no external change. A revised draft needs a new decision.
5. Lin can remove Jo after reviewing affected work. Jo's open view closes on revocation.
   Preserve prior authorship in Studio. Personal work remains available to Jo.

## Authority

| Action | Owner | Member | Pending or removed |
|---|---|---|---|
| Read shared history and artifacts | Yes | Yes | No |
| Comment and start tasks | Yes | Yes | No |
| Stop a task | Any | Own | No |
| Approve or decline publication | Yes | No | No |
| Manage members, runner, limits and transfer | Yes | No | No |
| Reach another person's private context | No | No | No |

Use stable account IDs for people. Devices authenticate independently and can be revoked
separately. Team membership applies across that person's authorized devices. Keep bot, person
and device identities separate. A name, a client-supplied role or possession of a conversation
ID proves nothing.

## Enforcement and isolation

Keep a single membership list for the pilot. Show each person's role, access to history
and ability to run tasks alongside the bound sandbox. An owner can inspect the same
effective permissions the host checks. A member may direct the shared bot within the
project but cannot replace its runner, change credentials or enable tools. Otherwise a
routine task could change the authority of every subsequent task.

Treat each control-plane installation as a separate identity domain. Include its identity
in the grant audience, local cache keys and sandbox registration. Switching servers requires
fresh authentication. Matching emails and project IDs do not transfer grants. If the
configured server is unreachable, never route the request to a different installation.

Cloud owns membership, invitations and a monotonically increasing membership version.
A team gateway authenticates each request and subscription. Expose only project-scoped endpoints.
Never return the host's normal roster, pairing secret or unrestricted relay connection.
The Rust host owns the task state machine. Resolve the target from team, project, bot and
task IDs and compare current membership, device, action and resource at every entry, including
history pages, attachment fetches, streams, notifications and worker callbacks. Authorize only
the intersection of membership, runner policy and task scope. Default deny unknown methods.
Use opaque notification references and reauthorize on open.

### Customer sandbox contract

Start with one supported adapter. An owner registers a customer-operated runner outside the
task VM with a single-use challenge scoped to the team and project. Store an opaque binding ID
and generation. Keep provider administration keys on the customer side. Reject a runner bound
to another tenant. Require a fresh isolated VM, restricted egress and teardown before enabling
execution. A heartbeat proves liveness only. The customer must trust its infrastructure
administrators, who may see workloads. Never use a shared personal host as a fallback.

Issue a short lease for one task and generation. Validate the authenticated tenant on every
lookup, including object keys and callback deduplication. Rotate the generation on replacement.
Reject old callbacks and stop the runner on lease expiry. On provider quota exhaustion, pause
and show the owner how to restore capacity. Never charge a different account. Report runtime
as an estimate only. The provider's invoice is authoritative.

Use a dedicated disposable VM with an isolated checkout per task. A worktree alone cannot
isolate people. Mount no personal home, host sockets, parent checkout, browser profile,
memory, account instructions, personal MCP servers or credentials. Scope caches, search,
logs, attachments and persisted context to the project. Restrict network egress to approved
destinations. Provide a clean repository snapshot without Git credentials. Treat repository
instructions and generated output as untrusted. A separate broker holds short-lived,
repository-limited credentials and performs only the exact approved operation. The agent
cannot call it directly. Preserve the same restrictions and authorized context across the
shared fallback chain. Stop if the next agent cannot honor them.

## Ordering and recovery

- Assign a server sequence and de-duplicate by project, actor and request ID. Queue overlapping
  writes to the same branch. Show the queue and recheck the base before applying a patch.
- Bind approval to the operation, project, task, target, immutable patch digest, base, membership
  version and expiry. Revalidate at dispatch. Atomically move a pending decision to one outcome
  and enqueue one durable operation. A second device gets the winning state. Reconcile an
  ambiguous provider response against a stable branch and operation ID before retrying.
- Revocation increments the version, ends streams, invalidates pending grants and cancels queued
  work from the removed actor. Stop their running jobs, quarantine drafts for owner review and
  revoke runner tokens. Serialize revocation with authorization at the broker. Report operations
  already dispatched and reconcile them. Never promise to undo an external effect.
- Fail closed when current membership cannot be checked. Stop streaming and pause execution
  on disconnect. Hide shared content offline, clear caches on revocation and refresh membership
  before fetching history again. No replay of approvals. No revocation can recall a saved copy.
- Transfer only to an active member after both confirm with fresh authentication. Confirm sandbox ownership
  and replace personal integration grants before switching. Atomically swap roles and invalidate
  outstanding decisions. The sole owner cannot leave. Pause if the runner loses authorization.

## Rollout and proof

Keep execution disabled until isolation and revocation tests pass. Start with synthetic accounts,
then an opt-in pilot. A kill switch blocks starts and publication, stops runners and preserves
authorized history. Older clients see no team data and cannot use personal methods as a fallback.
Desktop uses the sidebar switcher, phones use the same switcher above the chat list. Terminal
shows the active scope before input. Supply named controls, keyboard traversal, spoken status,
localized labels and a persistent project name in every composer.

Keep a restricted audit log of actor, device reference, time, action, resource ID and outcome.
No tokens, chat bodies, diffs or credentials. Product analytics count actions, results and failure
categories only. Update the manual and site examples when the feature ships.

| Exercise | Required evidence |
|---|---|
| Resend an invite, then open both links | Only the new link works. A copied project URL gives a nonmember no access. |
| Present an otherwise valid grant from another installation | No access, cached history or automatic registration, even for identical account and project IDs. |
| Remove a member and invite them back | Retain project outputs and original attribution. Require a new grant. Old subscriptions and approval cards stay invalid. |
| Bind the same runner to two teams with identical project names | Refuse the second binding. Reject foreign object IDs, cache reads and callbacks without disclosing existence. |
| Disconnect, exhaust quota or replace the sandbox during execution | No personal fallback or publication. Lease expires, stale results fail and teardown is recorded or flagged for the owner. |
| Invite two accounts with the same display name | Wrong account, expired link and repeat acceptance fail. Only the intended account joins. |
| Switch spaces and inspect search, files, notifications and fallback | Seeded personal markers never appear in the runner, team responses or logs. |
| Send twice and race two owner devices | One task, one decision and at most one PR, including provider timeout and host restart. |
| Deny, change the diff or try a member request directly | No publication. A new review shows the changed revision. |
| Remove while streaming or offline, then reconnect | No later authorized reads, queued writes or replay. A stale device loses the team view. |
| Transfer or disable the runner | Exactly one owner remains. Prior grants fail. No personal credentials are reused. |
| Walk desktop, both phones and terminal against isolated hosts | Same authorship and permissions across clients, keyboard and screen reader checks, older client denied. |
