---
description: Read before you move more of the host's memory into the database for a restart (ceilings, the network outbox, sign-ins), or when you ask why the handoff works from rows and stored actions.
status: building
updated: 2026-12-28
---
# Host handoff state: the database as the source of truth

Phases 0 to 3 are built: an agent, its turn, its cards and its approvals come through a clean restart and a crash. How that works is in [agents that outlive a host restart](../architecture/agent-shim.md), [the rows a new host restores](../architecture/agent-shim/handoff-state.md) and [stored actions](../architecture/agent-shim/stored-actions.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What is left](#what-is-left)
- [The tests as planned](#the-tests-as-planned)
- [Risks](#risks)

## Goal

A new host takes over everything the last one held in memory, whether that one stopped cleanly, crashed or lost power, through one mechanism in the database, and new kinds of state can't be forgotten. Before it, a record copied by hand at a clean stop was all there was: [what a restart lost](host-handoff-state/what-was-lost.md).

## Decided

- 2026-12-12: The database is the source of truth and memory a cache; state is written in the step that changes it. Why: a record written only at a clean stop leaves nothing after a crash, a kill or a power loss.
- 2026-12-12: One mechanism (version, upgrade steps), not one table. Why: each kind lives in the table that fits it; stored actions have their own because they are queried by status.
- 2026-12-12: Every field is classified derived, durable or live. Why: a field left out of the record in silence was the fault of #948.
- 2026-12-12: Fields are classified by a derive macro (`#[derive(Handoff)]`), and the build fails on an actor field without a class. Why: a new field must choose whether it is handed over.
- 2026-12-12: A value with one owner is stored once and read there, never copied and reconciled at start. Why: a thread's mode, kept in two rows, drifted.
- 2026-12-12: The shim keeps an agent when its host crashes, up to 10 minutes for a host to attach, then stops it. Why: state written as it changes lets the next host adopt from the database.
- 2026-12-12: A stale approval fails and says what changed; its card isn't shown again. Why: not recorded.
- 2026-12-12: An external effect that can't be checked ends `failed` with "interrupted by a host restart; check before retrying" and never runs again on its own. Why: not recorded.
- 2026-12-12: Phase 1 marks the old card void beside the new one. Why: it needs no new mechanism, so it ships first. Built as `askedAgain` on an `expired` card, so older apps still read it as expired; phase 2 replaced it with binding to the same card.
- 2026-12-12: The shim's own protocol stays out of this. Why: it is a wire between two processes of the same build, already versioned.
- 2026-12-12: A tool call's key is a random UUID the bridge makes, not the MCP request id. Why: each connection numbers its own requests.
- 2026-12-18: An action's level is stored and never worked out again, and a restart never approves anything. Why: ceilings are memory, so a gate worked out again could say the mode asks nothing.
- 2026-12-18: The agent's own requests aren't rows. Why: the shim already holds them, and a row would be a second copy.
- 2026-12-19: Durable fields aren't generated into the row's struct; the derive lists them and a test finds each its place. Why: they don't map one to one.
- 2026-12-19: The running turn is a row of its own, not a field of the actor row. Why: entry writes save it in their own transaction, and an agent without a shim (Windows) has a turn but no actor row.
- 2026-12-19: A tied agent has no row, rather than a tie stored in it. Why: the next host finds none and stops it the way it stops any agent no row names.
- 2026-12-25: Only the host that serves brings the database up to date, never a command of a new version. Why: the older host may still be writing it.

## Parts

| Part | State | Pull request |
| --- | --- | --- |
| Phase 0: the gaps proven, queued messages handed on, a stop or a ceiling ties the agent | built | #956 |
| Phase 1: the agent's own cards handed over | built | #963 |
| Phase 2 (a): Codync's own approvals as stored actions | built | #1241 |
| Phase 2 (b, c): the agent's cards bound again, `request_decision` and plan-start cards kept open | built | #1259 |
| Phase 3 (a): `Durable`, the `durable` table, every actor field classified | built | #1280 |
| Phase 3 (b): the crash take-over | built | #1287 |
| Phase 3 (c): bot-to-bot turns carried across, since 2.66.0 by rounds | built | #1403, #1467 |
| Phase 4: everything else, kind by kind | open | |
| Phase 4: the lint for host state outside the actor | open | |

What each built phase found: [the log](host-handoff-state/phases.md).

## Open decisions

- Build phase 4, or stop here? Recommended: stop until PostHog or a report shows one of its losses hurting, then build that kind alone; phases 1 to 3 were the ones today's losses needed.

## Not doing

- Showing a stale approval's card again: it fails with why.
- Running an effect again when nobody can tell whether it happened.
- Keeping an old mechanism beside the new one: an older host's record is read once through an upgrade arm, then deleted.
- Agents on Windows outliving their host: there is no shim there; their turns resume.

## What is left

Phase 4, kind by kind. Still only in memory on 2026-12-28:

- A network rule's ceiling over an idle agent's later work. It ties the agent to its host until it is stored (`Tie::Ceiling`).
- The network outbox: letters for a peer that is away (`crates/network/src/node/outbox.rs`), and which letters were taken.
- Waits for another computer's mailbox (`Waiting.mailboxes`), cloud-assistant replies, request budgets.
- A turn's memory write credit (`chat/memory/turns.rs`).
- A sign-in in progress, short-lived, with expiry (`market/oauth.rs`).
- The remaining `kv` families (`fallback.*`, `context.*`, `compaction.*`, `cache.*`, `network_*`, …), which would take `Durable`'s versions.

Bots' questions and answers to other computers are no longer lost: they go again since rounds (#1467).

The lint, a `tools/repo-lint.mjs` check: a `Mutex`/`RwLock`/`DashMap` field on a type registered as host state (`Hub`, and each service struct listed in the lint's table) needs a `// handoff: derived|durable|live — why` comment, and `durable` needs a `Durable` impl named after it. It turns on once the table of registered types is complete.

### Every field classified, checked by the compiler

Built for `Actor` and `Conn`: [the three classes and the derive](../architecture/agent-shim/handoff-state.md#every-field-classified-checked-by-the-compiler). The derive's error message names this heading.

## The tests as planned

Samples of every past version and the restart harness are built ([tests](../architecture/agent-shim/handoff-state.md#tests)). The strategy that fills every field, the lints and the fault-injection points below weren't found in the code on 2026-12-28.

- **A round-trip test per durable kind**, generated by the derive: build a value with every field set to a non-default
  (a `Arbitrary`/`proptest` strategy), put it, get it, and compare. A field that isn't persisted, or doesn't read back,
  fails. One more test per kind reads a stored sample of every past `VERSION` (fixtures in
  `host/tests/fixtures/durable/<kind>/v<N>.json`, added whenever `VERSION` is bumped, checked by a lint) and checks it
  upgrades.
- **Kill-and-restart harness** (`host/tests/handoff_e2e.rs`, on the `agent_kept_e2e` fixtures): put a host in a state,
  then end it with **SIGKILL** (and separately a clean stop), start the next host, and check what it shows and does.
  States: mid-turn streaming; mid-turn with an agent card; idle with an agent card; a Codync approval pending; approved
  but not executed; executing; a queued user message; a stop requested mid-turn; a rewind waiting; a ceiling holding
  an idle agent; a Bypass-permissions thread (#948); a network letter waiting for an away peer. A table lists each
  state and its expected outcome, and a new `Tie` or `#[handoff(live)]` field without a row in it fails a lint.
- **Crash between steps.** Fault-injection points (`#[cfg(test)]` hooks) around each action transition and each
  restore step, so a test can kill the host between "approved" and "executing", between the effect and "done", and in
  the middle of restore.
- The `turn_kept` analytics stay. `handoff_restore_failed` (`kind`, `version`, `reason`) is added, with an insight on
  the *Bug fixes* dashboard.

## Risks

- **Write volume.** Writing on change adds SQLite writes on hot paths (streaming, tool updates). Mitigation: the actor
  row is written at the existing flush points, never per chunk, and only when it changed. Measured in 3(b): about 6
  writes a second while a turn streams with tool calls, about 1 when it's quiet; WAL kept.
- **`synchronous=NORMAL` can lose the last commits on a power loss** (never on a process crash, with WAL). Accepted: a
  power loss also stops the agents, and the turn resumes the old way. The risk that matters is an external effect done
  while its `done` was lost; the `executing` check by idempotency key covers it.
- **Adopting after a crash revives a half-written state.** A row written mid-change could describe a moment that never
  finished. Each write is one transaction, and the row always describes a state the actor was in; restore validates
  (the shim's `Hello` pid and `ack` must match), else stops the agent and resumes the old way, as an `unreadable` record
  does today.
- **Two hosts.** A host that looks crashed but still runs (hung) and a new one could both act. The data folder's lock
  (`service/mod.rs`, "another codync-host is already running") keeps a second host from starting, and every action
  transition is a compare-and-set, so even then an action can't run twice. Tested in 3(b): a second host refuses to
  start while a SIGSTOPped one holds the lock. A hung host stays hung only until the watchdog aborts it, which frees
  the lock; the shim also takes only its newest connection.
- **Downgrades.** A host older than the newest row it finds leaves it unread. Codync never ships a downgrade on
  purpose, but a user reinstalling an older build loses handoff state for that restart, as today.
- **Scope creep.** "Everything in RAM" is about 70 actor fields and 30 services. The classification makes most of them
  derived; only phase 1–3 are needed to fix today's losses. Phase 4 can stop wherever the data says losses stop.
