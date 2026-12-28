---
description: "Read before you work on roadmap track 4, cloud agents: its goal, open design questions and acceptance."
status: proposed
updated: 2026-12-28
---

# Cloud agent infra

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What exists today](#what-exists-today)
- [Scope](#scope)
- [Acceptance](#acceptance)
- [Delivery](#delivery)

## Goal

A coding agent runs in the cloud as dependably as on the user's own computer: the stage 1 flow (daily conversation → project → coding task → result → back) works on a cloud computer, it is there when the user has no computer running, it costs the user little while idle, and when something fails the user learns what and can recover without losing durable work.

"Cloud agent infra" is the whole path that serves this: provisioning and lifecycle, the agent's install and sign-in there, secrets, reachability, updates, observability and recovery. It is a technical track, not a product stage: it serves stage 1 (the personal agent without a local computer) and stage 2 (the cloud computer as one destination among the user's computers), and the product stages keep their order. Reached when the [acceptance](#acceptance) holds.

## Decided

- 2026-12-04: Cloud agent infra is the next focus of design and optimization, [roadmap track 4](../roadmap.md#4-cloud-agent-infra). Why: it carries the stage 1 flow onto cloud computers and opens stage 2. The design below has no yes yet.

## Parts

Each is a point of the [scope](#scope).

| Part | State | Pull request |
|---|---|---|
| Execution destination | open | |
| Provisioning and lifecycle | open | |
| Cost and idle shutdown | open | |
| Agents in the cloud | open | |
| Secrets and the vault | open | |
| Network and reachability | open | |
| Observability | open | |
| Update channel | open | |
| Reliability and recovery | open | |

## Open decisions

- **Whether to start, and in what order.** Recommended: answer the design questions here first, then one vertical slice on Boat (a task sent to a cloud computer, run, inspected), then harden one scope area after another (the reason isn't recorded).
- **Workspace model**: does a project live on the cloud computer's disk (cloned once, kept across sleeps) or is it checked out per task and pushed back? What does "inspect the result" mean when the user's laptop is off? No recommendation yet.
- **Idle definition**: which kinds of work hold a cloud computer awake, for how long, and how the user overrides it (keep awake for an hour, never sleep) without surprise bills. No recommendation yet.
- **Wake latency budget**: what time to first reply is acceptable for a message, a routine, a cloud assistant, and whether a warm tier (pause with memory, a faster provider) is worth its cost. No recommendation yet.
- **Agent sign-in on a headless machine**: which agents support device-code or pasted-code sign-in today, and what the apps do for the rest. No recommendation yet.
- **Host isolation from agents**: run the host under a user of its own, or seal new secrets to the keeper's key so the host only relays ciphertext. No recommendation yet.
- **State machine ownership**: what the Cloudflare Worker records per machine and operation (D1), and how a stuck operation is detected, retried and shown. No recommendation yet.
- **Rollout**: batches, the health signal that stops one, and rollback. No recommendation yet; a first sketch is in [staged rollout](codync-cloud.md#staged-rollout).
- **Fleet health**: whether the Cloudflare Worker polls hosts (MausBot does every 5 minutes) or the hosts report, and what the operator dashboard shows without content. No recommendation yet.
- **Another provider**: which need decides it (an Asian region, a wake under a second). Recommended: none until the above works on Boat and a concrete need asks for it.

## Not doing

- **Codync paying for machines**: Codync stays free and users bring their own provider account ([decided 2026-11-06](codync-cloud.md#decided)).
- **Multiplayer cloud computers**, and **moving a live session between computers unnoticed**: out of scope here. Why is not recorded.

## What exists today

[Codync Cloud](../features/codync-cloud.md) and its detail pages say how cloud computers work: [providers](../features/codync-cloud/providers.md), [sleep and wake](../features/codync-cloud/sleep-and-wake.md), [updates](../features/codync-cloud/updates.md), [agents and secrets](../features/codync-cloud/agents-and-secrets.md). This plan builds on them. Two numbers and a gap to start from:

- Measured wakes on Boat: about 4 s warm and 7.7 s cold from the resume to the relay ([trial log](../archive/codync-cloud-providers/boat-trial.md#findings)). What a user pays by hours awake: [costs](../archive/codync-cloud-providers/why-boat.md#costs).
- The `cloud_*` [events](../reference/analytics-events.md) cover keys, computers, sleep and the keeper, and the wakes only when the owner shares analytics. Otherwise there are only the Cloudflare Worker's error logs: no health poll and no fleet dashboard.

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
5. **Secrets and the vault.** Close the open follow-ups of [agents and secrets](codync-cloud.md#agents-and-the-hosts-secrets)
   and of [testing](codync-cloud.md#follow-ups-found-while-testing); MFA for accounts with a cloud computer;
   [encryption at rest](codync-cloud.md#encryption-at-rest) where the provider has none.
6. **Network and reachability.** Wake on every path that should reach it (devices, mailbox, webhooks, cloud
   assistants, codync-network peers), reconnect quickly after a wake (built for a pause Codync didn't ask for, once
   [102 s on InstaBox](../archive/codync-cloud-providers/instabox-and-e2b.md#verified-on-a-real-instabox-machine-2026-10-24-host-2240) and not measured there
   again: `host/src/remote/relay/pulse.rs` sees the wall clock jump, pings the relay at once and replaces a dead
   connection within about 20 s; a sleep Codync asked for reconnects through `wait_for_wake` in
   `host/src/remote/managed.rs`), and say plainly when a computer is asleep, waking or
   unreachable.
7. **Observability.** Per-operation outcomes and durations (provision, claim, wake, sleep, update, restore), failure
   categories, provider errors, a fleet view of versions; never content.
8. **Update channel.** The [staged rollout](codync-cloud.md#staged-rollout) with a health check (not built: every cloud computer takes its target at its
   next sleep), keeper updates, dev computers on the dev channel.
9. **Reliability and recovery.** Durable work across sleep, provider outages, an expired snapshot, a failed update
   (rollback), and a user's way to get back a computer that won't wake.
10. **Providers.** Another adapter only once the above works on Boat and a concrete need asks for it (region, wake
    speed); the seam stays the Cloudflare Worker's provider files, and the apps show the offers the Cloudflare Worker lists.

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

Not started. Track each step's issue, PR, release and acceptance evidence here; current behavior goes to the feature pages as it lands. Cloud changes follow the [manual deployment rules](../guides/environments-and-deployment.md#releasing-cloud-changes).
