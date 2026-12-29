---
description: Read before you add state that must outlive a host, a field to Actor or Conn, or a version of the actor or turn row, and when a row doesn't read at start (handoff_restore_failed).
---
# State a new host restores

What an [agent that outlives its host](../agent-shim.md) needs from the last one stands in the database, written as it changes. Why it is built this way, and what still is only in memory: [the plan](../../plans/host-handoff-state.md).

## Contents

- [The principle](#the-principle)
- [The three classes](#the-three-classes)
- [`Durable`: one interface for every piece of handoff state](#durable-one-interface-for-every-piece-of-handoff-state)
- [Every field classified, checked by the compiler](#every-field-classified-checked-by-the-compiler)
- [Restore order at host start](#restore-order-at-host-start)
- [Tests](#tests)

## The principle

1. **The database is the source of truth; memory is a cache.** State is written in the same step that changes it, not
   when the host stops. A new host restores from the database whether the old one stopped cleanly, crashed or lost
   power. Adopting after a crash needs the connection's checkpoints in the row too: the shim's `socket` is written
   when the agent starts (else restore step 2 stops a shim no row names), and the handled-line number (`ack`) is
   written with the actor state it produced, before the host acknowledges those lines to the shim (the shim drops
   acknowledged lines and can't move its acknowledgment back). A clean stop only writes the final `ack` as it
   detaches. A turn's prompt answer and a tied agent are the exceptions ([the actor row](../agent-shim.md#the-actor-row-written-as-it-changes)).
2. **One mechanism, not one table.** Every piece of handoff state goes through the same interface, with a schema
   version and upgrade steps. Each lives in the table that fits it: per-bot actor state in one table, cards in
   `entries`.
3. **Classify every field.** A field of `Actor` or `Conn` nobody classified fails the build. State outside the actor isn't
   checked yet ([what is left](../../plans/host-handoff-state.md#what-is-left)).

## The three classes

| Class | Meaning | What the new host does | Examples |
| --- | --- | --- | --- |
| **(a) derived** | Can be recomputed from durable state, or re-queried from its owner | Recomputes on start; never stored | Runtime status (from the turn row), capabilities (from `init`), timers, caches, SSE subscribers, usage polls, push dedupe |
| **(b) durable** | Can't be recomputed or re-queried | Reads it through the mechanism | Session modes (ACP can't re-list them mid-session), `init`, the turn's entries so far, what holds the turn |
| **(c) live** | A connection or a half-run future | Persists the **intent**, never the object, and replays it | The ACP link (the shim holds it; the record names its socket), an approval's `oneshot` (→ a stored action), an MCP call in flight (→ an idempotent call id) |

Rules for choosing:

- **Derived needs a way to ask.** A value is derived only if its owner can be asked again. Claude Code's modes are
  not (they come once, in `session/new` or `session/load`), so they are durable. When in doubt, durable.
- **Derive, don't copy.** A value with one owner is stored once and read from there. A thread's mode that follows its
  bot is read from the bot, not copied into the thread's row and reconciled at start.
- **Live state gets an intent with an id and a state machine.** The id lets a new host find what was asked; the state
  machine says what is left to do.

## `Durable`: one interface for every piece of handoff state

```rust
/// State a new host restores, written as it changes.
pub(crate) trait Durable: Serialize + DeserializeOwned {
    /// The kind's name, the first half of its rows' key.
    const KIND: &'static str;
    /// Bumped on every change to the stored shape.
    const VERSION: u32;
    /// Upgrades a stored value from `from` to `from + 1`; one arm per past version, never removed while a released
    /// host can still have written it.
    fn upgrade(from: u32, value: serde_json::Value) -> Result<serde_json::Value>;
}
```

- **Storage.** A `durable(kind TEXT, key TEXT, version INTEGER, value TEXT, PRIMARY KEY(kind, key))`
  table (no `rev`: clients never sync these rows), one row a kind and key. Two kinds stand in it: `actor` (`Kept`, the
  [actor row](../agent-shim.md#the-actor-row-written-as-it-changes)) and `turn` (`Inflight`, the turn that runs). Stored
  actions have [their own table](stored-actions.md), because they are queried by status, and a conversation's rounds and
  questions theirs ([restart](../../features/conversations/restart.md)).
- **Writes** go through `Store::put<D: Durable>(key, Option<&D>)` (none deletes), and a `Put` handed to
  `update_entries_kv`, so a state change and the entry it causes are saved in one transaction.
- **Reads.** `Store::get<D: Durable>(key) -> Result<Option<D>>` runs the upgrade chain from the stored version. **A row
  that won't decode is an error that is logged and reported** (`handoff_restore_failed`, `kind`, `version`), never
  `None`. A row whose version is **newer** than this host knows (a downgrade) is left in place, unread, and reported;
  the host goes on without it, as it does without a record today.
- **Debounce.** Turn text streams. The streamed segment (`seg`) is already flushed to its entry every few hundred ms
  (`Seg::Open` `flushed`), and the actor row is written at the same points, not per chunk. Fields that change per
  chunk stay in the entry, and the actor row only names the entry.

## Every field classified, checked by the compiler

A derive macro (`#[derive(Handoff)]`, in a small `host/crates/handoff-derive`) on `Actor` and `Conn` requires each field
to carry one attribute: `#[handoff(durable)]`, `#[handoff(derived = "how")]`, `#[handoff(live = "intent")]`. A field
without one is a compile error whose message names the three choices and links the plan. `durable` fields are not generated into the row's struct, because they don't map one to one (`seg` is
an enum stored as the open segment, `modes` a per-session map stored as the kept session's, the cards three maps
stored as one list). The derive lists them (`HANDOFF_DURABLE`, in test builds), and a test
(`adopt::tests::every_durable_field_has_its_place_in_a_row`) fails when a durable field has no place in a row, or a
row key is filled by nothing. The bug class of #948 (a new `Conn` field never reaching the record) can't be written:
an unclassified field doesn't build, and a durable one without its row fails the test.

## Restore order at host start

1. The host takes the data folder's lock and the port, then brings the database up to date (`Store::take_over`): its
   migrations, and an older host's `agent.kept.*` and `turn.inflight.*` records as version 0 rows.
2. **Shims.** `Adoptions::restore` reads each actor row through its upgrades and stops every shim none names, with whatever
   the [record beside a socket](../agent-shim.md#no-agent-left-behind) still names. A row that doesn't read is reported
   and let go, for that key alone. An agent that can't be adopted is stopped the same way, before its turn resumes.
3. **Cards** (`Hub::start`). `expire_pending_but` closes only what nobody can answer any more. A kept agent's cards stay
   open, and `actions::restore` keeps, expires or sets aside the [stored actions](stored-actions.md).
4. **Services that restore themselves**: routines, networks, what a home hadn't read of its records.
5. **Actors**, each taking its row (`take_over`, `take_idle`) or resuming the old way.
6. **Work, then queued messages**: `work::restore`, then each queued message goes to its bot again (`hand_on_queued`).
7. **What needs the actors**: resends, conversations' rounds, calls, workflows, and last the approved actions that hadn't
   run (`Resume::run`).

## Tests

- Every past version of a kind has a stored sample (`host/tests/fixtures/durable/<kind>/v<N>.json`), read back whole by the
  kind's tests. Raising `VERSION` takes a new sample and an `upgrade` arm.
- `host/tests/handoff_e2e.rs` and `agent_kept_e2e.rs` put a real host in a state, end it with a clean stop or a SIGKILL,
  start the next one and check what it shows and does.
