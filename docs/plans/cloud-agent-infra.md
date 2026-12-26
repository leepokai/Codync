---
description: "Read before you work on roadmap track 4, cloud agents: its goal, open design questions and acceptance. Proposed."
---

# Cloud agent infra

Status: **proposed** (2026-12-04). The owner's next design and optimization focus, [roadmap track
4](../roadmap.md#4-cloud-agent-infra). This page names the goal, what exists, the open design questions and the
acceptance; it describes no new shipped behavior. How cloud computers work today stays in [Codync
Cloud](codync-cloud.md) (BYOC, Boat first, released in 2.43.1) and the pages it links; this plan builds on that page
and does not repeat it.

## Contents

- [Goal](#goal)
- [What exists today](#what-exists-today)
- [Scope](#scope)
- [Open design questions](#open-design-questions)
- [Acceptance](#acceptance)
- [Delivery](#delivery)

## Goal

A coding agent runs in the cloud as dependably as on the user's own computer: the stage 1 flow (daily conversation →
project → coding task → result → back) works on a cloud computer, it is there when the user has no computer running,
it costs the user little while idle, and when something fails the user learns what and can recover without losing
durable work. Codync stays free; users bring their own provider account
([owner, 2026-11-06](codync-cloud.md)).

"Cloud agent infra" is the whole path that serves this: provisioning and lifecycle, the agent's install and sign-in
there, secrets, reachability, updates, observability and recovery. It is a technical track, not a product stage: it
serves stage 1 (the personal agent without a local computer) and stage 2 (the cloud computer as one destination
among the user's computers), and the product stages keep their order.

## What exists today

| Area | Today | Where |
|---|---|---|
| Provisioning | Bring your own cloud: the user pastes a key for their Boat, InstaBox, E2B or boxd account, the Cloudflare Worker keeps it sealed and creates one machine per cloud computer (up to 3 per account, one size, `small`), behind one provider `Driver` (`cloud/machines/src/`); first-boot claim, then `Approval::Auto` for the account's devices; started from the phone's first setup or Computers → Codync Cloud | [Codync Cloud](codync-cloud.md#bring-your-own-cloud), `cloud/src/cloud-machines.ts`, `cloud/src/cloud-credentials.ts`, `cloud/machines/` |
| Image and setup | The provider's stock image plus `cloud/src/cloud-setup.ts`: the host and its agents run as `codync-agent` (no sudo), the secrets in the keeper | [agents and the host's secrets](codync-cloud.md#agents-and-the-hosts-secrets) |
| Lifecycle | The host decides it is idle (`host/src/remote/managed.rs`: 10 minutes without a device, turn, run or setup terminal, awake at least 2 minutes after a start, no routine due within 5 minutes) and asks to sleep (Boat stops, InstaBox pauses); measured wakes on Boat about 4 s warm and 7.7 s cold to the relay; the relay wakes it on a device connection, mailbox message, routine webhook, access request or the routine time it asked for; day-10 backup, restore from it on a cold wake | [Boat build order](codync-cloud.md#build-order-on-boat), [snapshots](codync-cloud.md#snapshots-backups-and-deleting-them), `cloud/src/relay-wake.ts` |
| Cost | Boat bills only while awake; disk free for 14 days of sleep; measured usage and price tables | [costs](codync-cloud.md#costs) |
| Agents | Whatever the image ships plus installs into the agent user's home; sign-in from any device through the agent's setup terminal; login profiles | [sign-in](codync-cloud.md#sign-in), [login profiles](../features/login-profiles.md) |
| Secrets | The keeper (`codync-host keeper`) holds the vault, its key fetched from the Cloudflare Worker at each start; API keys proxied so agents use them without reading them | [agents and the host's secrets](codync-cloud.md#agents-and-the-hosts-secrets), `host/src/keeper/` |
| Reachability | Outbound relay socket only, no public port; codync-network and cloud assistants reach it like any computer | [remote relay](../reference/remote-relay.md), [codync-network](../features/codync-network.md) |
| Updates | The cloud owns the host's version: soft update before sleep to what every recent device can talk to, an app that needs a newer host updates it first, hard update floor for emergencies; dev computers follow the [dev release channel](../guides/development/releases.md#dev-release-channel) | [cloud soft update](codync-cloud.md#cloud-soft-update-雲端弱更新-the-default) |
| Observability | `cloud_*` events: key saved, computer created/deleted, sleep asked, keeper checked; the Cloudflare Worker's woken (with cause) and awake (seconds, attempts) only when the owner shares analytics; otherwise Cloudflare Worker `console.error` logs, no health poll and no fleet dashboard | [analytics events](../reference/analytics-events.md) |
| Testing | Isolated per-worktree runs on a local Cloudflare Worker and throwaway machines; a persistent Dev computer | [cloud computer testing](../guides/cloud-computer-testing.md) |

## Scope

1. **Execution destination.** A cloud computer as an explicit place to run a thread or task from any client: which
   computer, which project there, how the repository gets there (clone, push back, a PR), and where the result is
   inspected. Ties into [stage 2](../roadmap.md#2-personal-agent-across-computers) handoff.
2. **Provisioning and lifecycle.** Create, claim, sleep, wake, back up, restore, delete; idempotent provider calls and
   a recorded state machine per machine, so a half-finished operation resumes or rolls back instead of leaving an
   orphan.
3. **Cost and idle shutdown.** The idle rule (what keeps a computer awake: turns, threads, dev servers, background
   work, a connected device), wake latency, start-limit budgets, sizes; the user sees what their cloud computer costs.
4. **Agents in the cloud.** Installing and updating agents in the agent user's home, signing in headless (device codes,
   pasted codes), sign-ins that survive sleep, snapshot and restore, and agent updates the image doesn't bring.
5. **Secrets and the vault.** Close the keeper's open follow-ups: a host compromised by its own agents, a disk copy that
   can still fetch the vault key; the provider's desktop as a path to root (InstaBox's Xvnc `:1` and VNC on
   `127.0.0.1:5901` without auth, run by a passwordless-sudo user: deny `codync-agent` that display and port, or stop
   the provider's desktop; check Boat's Xorg `:0`; [follow-up 4](codync-cloud.md#follow-ups-found-while-testing)); MFA
   for accounts with a cloud computer; encryption at rest where the provider has none.
6. **Network and reachability.** Wake on every path that should reach it (devices, mailbox, webhooks, cloud
   assistants, codync-network peers), reconnect quickly after a wake (built for a pause Codync didn't ask for, once
   [102 s on InstaBox](codync-cloud.md#verified-on-a-real-instabox-machine-2026-10-24-host-2240) and not measured there
   again: `host/src/remote/relay/pulse.rs` sees the wall clock jump, pings the relay at once and replaces a dead
   connection within about 20 s; a sleep Codync asked for reconnects through `wait_for_wake` in
   `host/src/remote/managed.rs`), and say plainly when a computer is asleep, waking or
   unreachable.
7. **Observability.** Per-operation outcomes and durations (provision, claim, wake, sleep, update, restore), failure
   categories, provider errors, a fleet view of versions; never content.
8. **Update channel.** The staged rollout with a health check (not built: every cloud computer takes its target at its
   next sleep), keeper updates, dev computers on the dev channel.
9. **Reliability and recovery.** Durable work across sleep, provider outages, an expired snapshot, a failed update
   (rollback), and a user's way to get back a computer that won't wake.
10. **Providers.** Another adapter only once the above works on Boat and a concrete need asks for it (region, wake
    speed); the seam stays the Cloudflare Worker's provider files, and the apps show the offers the Cloudflare Worker lists.
11. **Docs in step with the code.** [Codync Cloud](codync-cloud.md)'s Architecture, Flows and Changes sections
    predate BYOC and the provider `Driver`; rewrite them from the code as this track changes those parts.

Out of scope here: Codync paying for machines, multiplayer cloud computers, transparent migration of a live session
between computers.

## Open design questions

- **Workspace model**: does a project live on the cloud computer's disk (cloned once, kept across sleeps) or is it
  checked out per task and pushed back? What does "inspect the result" mean when the user's laptop is off?
- **Idle definition**: which kinds of work hold a cloud computer awake, for how long, and how the user overrides it
  (keep awake for an hour, never sleep) without surprise bills.
- **Wake latency budget**: what time to first reply is acceptable for a message, a routine, a cloud assistant, and
  whether a warm tier (pause with memory, a faster provider) is worth its cost.
- **Agent sign-in on a headless machine**: which agents support device-code or pasted-code sign-in today, and what the
  apps do for the rest.
- **Host isolation from agents**: run the host under a user of its own, or seal new secrets to the keeper's key so the
  host only relays ciphertext.
- **State machine ownership**: what the Cloudflare Worker records per machine and operation (D1), and how a stuck operation is
  detected, retried and shown.
- **Rollout**: batches, the health signal that stops one, and rollback.
- **Fleet health**: whether the Cloudflare Worker polls hosts (MausBot does every 5 minutes) or the hosts report, and what the
  operator dashboard shows without content.
- **Second provider**: which need decides it (Asia region, sub-second wake), and the adapter seam it requires.

## Acceptance

Measured end to end on a real provider account, on iPhone, Android and desktop:

- From a phone with no other computer, a user provisions a cloud computer, signs into an agent and runs the stage 1
  flow on a project there; they inspect the result from another device.
- The computer sleeps when idle and wakes for a device, a message, a routine and a cloud assistant; time to first
  reply after a wake is measured and within the agreed budget.
- A failed provision, wake, update or restore ends in a state the user sees with its reason and a way to recover; no
  orphaned machine, snapshot or bill.
- Agent sign-ins, projects and bot memory survive sleep, a cold wake from backup and a host update.
- Agents can't read proxied secrets; the keeper check reports unlocked and no sudo.
- Each operation above has a PostHog outcome and duration, so regressions show on a dashboard.

## Delivery

Not started. Order to be agreed with the owner: the design answers above first, then one vertical slice (a task sent
to a cloud computer, run, inspected) on Boat, then hardening per scope area. Track each step's issue, PR, release and
acceptance evidence here; current behavior goes to [Codync Cloud](codync-cloud.md) and the feature pages as it lands.
Cloud changes follow the [manual deployment rules](../guides/environments-and-deployment.md#releasing-cloud-changes).
