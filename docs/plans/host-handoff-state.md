# Host handoff state: the database as the source of truth

**Status: approved** (2026-12-12; the owner approved the design and every recommendation, see
[decisions](#decisions)). Phases 0 and 1 are built; later phases are not started. The owner asked for the host's in-memory working state to be recorded through one
database mechanism, so that whatever a new host needs from the old one goes through a single consistent design and
fewer things are forgotten ("盡量把在 RAM 裡面的工作狀態都 DUMP 出來透過統一 DB 架構紀錄，未來 host 有新的需要交接的資料也可以透過一致化的架構減少錯誤").

Sources of truth this plan builds on (read them first; this page only says what changes):
[agents that outlive a host restart](../architecture/agent-shim.md), [architecture](../architecture/overview.md),
[conversation runtime](../architecture/conversation-runtime.md), [work: tasks and threads](../features/work.md),
[thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md) (its mailbox is one of the durable intents below),
[dev servers](../features/dev-servers.md), [routines](../features/routines.md), [follow-ups](../features/follow-ups.md),
[analytics events](../reference/analytics-events.md). Code: `host/src/agent/bot/adopt.rs`, `host/src/agent/shim/kept.rs`,
`host/src/agent/bot/inflight.rs`, `host/src/store/` (`entries.rs` `expire_pending`, `schema.rs`),
`host/src/chat/own_action.rs`, `host/src/agent/bot/updates.rs`, `host/src/mcp.rs` (`host_call`).

## Why

On 2026-12-12 (#948), threads taken over after a host restart refused their mode ("Claude Code doesn't have
bypassPermissions"). The handoff record (`agent.kept.<bot>`, the `Kept` struct) didn't carry the session's mode list,
and Claude Code lists modes only when a session opens, so the new host couldn't ask again. It was fixed by adding three
fields to `Kept`. That is the pattern this plan replaces:

- **The record is a snapshot taken at a clean stop.** `Actor::leave` writes it only during `Cmd::Shutdown` while
  `hub.is_stopping()`, after detaching from the shim. A crash, `kill -9`, an OOM kill or a power loss writes nothing. The
  shim then sees a connection end without `Detach` and stops the agent, and the turn is resumed the old way
  (`resume_interrupted`, from the `turn.inflight.<bot>` mark).
- **Nothing makes a new field choose whether it is handed over.** `Actor` and `Conn` hold about 70 fields. `Kept`
  copies about 25 of them by hand. A field added to `Conn` (as `modes` was) is silently left out unless someone remembers
  `Kept`. A field `Kept` lacks gets `#[serde(default)]`, so an old record still reads, with no version telling the reader
  what it is missing.
- **About 200 ad-hoc `kv_set`/`kv_set_json` writes across the host** each pick their own key, format and lack of
  version (`turn.inflight.` is a space-separated string; `kv_get_json` treats an undecodable value as absent, without a
  log).
- **What waits on a person lives in futures.** Codync's own approval cards (`own_action::approve`, the workflows'
  `confirm`) are a `oneshot` inside the HTTP handler of the `codync-host mcp …` call. A restart drops it. `host_call`
  retries only a connection that never opened, so a call in flight fails ("can't reach the Codync host"), and at the
  next start `expire_pending` marks the card expired.
- **The idle rule ties an agent to the old host when a card waits.** `idle_tie` returns `Tie::Card` for any pending
  card or question, so that agent stops with the host, even when the card is the agent's own `session/request_permission`.
  The shim already re-sends that request to the next host (it does so mid-turn today, `agent_kept_e2e.rs`). Phase 1
  narrowed the rule to Codync's own approvals (`Answer::Codync`).

### What is lost on a restart today

From the inventory (code read 2026-12-12; items marked † are read from the code and not yet shown by a test, so phase 0
proves them first):

| Lost | Why | Seen |
| --- | --- | --- |
| A message the user queued behind a running turn is marked **failed**, even when the agent and its turn are kept | `Hub::start` → `expire_pending` fails every `user` entry `status: queued` before any actor starts; the queue itself (`Actor::queue`) is memory | `handoff_e2e`; fixed in phase 0 |
| Every open card: the agent's permission requests, its questions, `request_decision` cards, plan-start cards, Codync's own approvals | `expire_pending` expires them all; mid-turn the shim re-asks the agent's requests and a **new** card appears, the old one shows expired (since phase 1 it reads "Asked again below", `askedAgain`) | code + `agent_kept_e2e` |
| An idle agent with a card waiting, and everything it ran in the background | `idle_tie` → `Tie::Card`; since phase 1 only Codync's own approvals (`Answer::Codync`) tie | `turn_kept` `failed` `card`: 0 in the last 30 days, so rare |
| Codync's own approval in flight (dev server, team change, workflow confirm) | the `oneshot` and the HTTP call die with the process | code |
| Any agent at all on a crash | no record is written; the shim stops the agent | design |
| A kept turn the user had asked to stop, or was rewinding: the next host forgets the stop, and the rewind's reply is dropped | `leave_turn` has no tie for `stop_requested`, `cancel_deadline`, `rewinding` | `handoff_e2e`; fixed in phase 0 (a rewind stops the turn, so it is the same tie) |
| A network rule's ceiling over an idle agent's later work: after the restart, its requests are answered under the bot's own mode | `idle_tie` doesn't check `ceilings.holds()`; the ceiling is memory | unit test; tied in phase 0 (`Tie::Ceiling`) until phase 4 persists ceilings |
| Mail for a peer that is away (codync-network outbox, 24 h letters), dedupe of letters taken, `asked` | all in `crates/network` `Node` memory | code |
| Remote-request waits, cloud-assistant replies, request budgets | `chat/team/remote.rs`, `assistant/replies.rs`, `requests.rs` memory | code |
| Memory write credit for the turn (`chat/memory/turns.rs`: "a host restart forgets turns") | memory | code |
| Per-session context usage, `reports_compaction`, `codex_home`, sessions other than the kept one | not in `Kept` | code |
| A sign-in in progress (PKCE verifier, device-flow polling) | `market/oauth.rs` `PENDING` | code |

PostHog, last 30 days of `turn_kept`: 1,124 idle agents left and 912 adopted; 419 mid-turn left and 311 adopted.
Failures were `shim_gone` 143 (mid-turn), `no_task` 87, `unclaimed` 70, `no_session` 37, `not_resumable` 23,
`restart` 23, `cancel` 12, `detach` 10, `agent_changed` 10, `unreadable` 8. Separately, `approvals_sync_failed` stage
`stale` fired 3,865 times. That stage means "at host start a thread's mode didn't match its bot's" (`align_threads`).
It is a copy of a value kept in two rows and reconciled at start, which is the drift this plan's
[derive, don't copy](#the-three-classes) rule avoids. Looked into in phase 0: it fires once per thread found
stale, almost always on the first start after an update (one device: 287 at one start), so it counts the drift a whole
run piled up. No thread ran with a stale mode: thread actors start in `work::pick_up`, after `align_threads` fixed
their rows (`handoff_e2e` `a_stale_threads_first_turn_after_a_restart_runs_in_its_bots_mode`). One cause was a bug:
group chats (side rows, not the box's) were aligned by the threads' rule, so a member with Thread settings' own mode
had each group chat set to it at every start and set back at its next room turn (`chat::group::chats::sync`); they now
align as they sync and aren't counted. A thread that ran on an agent lacking its bot's mode id keeps the stand-in's
equivalent id in its row (`keep_stand_in`), which the next start counts too. The event now carries `freer` (the stale
row asked nothing while its bot asks), the case that would matter; a later phase reads the thread's mode from its bot
instead of a copy.

Already done right, and the model for the rest: the task box's undelivered reports (`work::pick_up` re-delivers
`Task::report`), routines' state (`routines.v1`, `Starting → Pending`), follow-ups, workflow runs and approval steps
(`workflow_runs`/`workflow_steps`, `workflows::recover`), dev servers' wanted state (`dev-server:<id>`, restarted by
`scan::resume`), connector sign-in requests, fallback resend timers, rewind checkpoints. Each one writes its state when
it changes and restores it from the database at start, however the last host died.

## The principle

1. **The database is the source of truth; memory is a cache.** State is written in the same step that changes it, not
   when the host stops. A new host restores from the database whether the old one stopped cleanly, crashed or lost
   power. Adopting after a crash needs the connection's checkpoints in the row too: the shim's `socket` is written
   when the agent starts (else restore step 3 stops a shim no row names), and the handled-line number (`ack`) is
   written with the actor state it produced, before the host acknowledges those lines to the shim (the shim drops
   acknowledged lines and can't move its acknowledgment back). A clean stop only writes the final `ack` as it
   detaches.
2. **One mechanism, not one table.** Every piece of handoff state goes through the same interface, with a schema
   version and upgrade steps. Each lives in the table that fits it: per-bot actor state in one table, cards in
   `entries`, the network outbox in its own.
3. **Classify every field.** A field nobody classified fails the build.

### The three classes

| Class | Meaning | What the new host does | Examples |
| --- | --- | --- | --- |
| **(a) derived** | Can be recomputed from durable state, or re-queried from its owner | Recomputes on start; never stored | Runtime status (from the turn row), capabilities (from `init`), timers, caches, SSE subscribers, usage polls, push dedupe |
| **(b) durable** | Can't be recomputed or re-queried | Reads it through the mechanism | Session modes (ACP can't re-list them mid-session), `init`, the turn's entries so far, the queue, stop/rewind intent, ceilings, the network outbox |
| **(c) live** | A connection or a half-run future | Persists the **intent**, never the object, and replays it | The ACP link (the shim holds it; the record names its socket), an approval's `oneshot` (→ a stored action), an MCP call in flight (→ an idempotent call id) |

Rules for choosing:

- **Derived needs a way to ask.** A value is derived only if its owner can be asked again. Claude Code's modes are
  not (they come once, in `session/new` or `session/load`), so they are durable. When in doubt, durable.
- **Derive, don't copy.** A value with one owner is stored once and read from there. A thread's mode that follows its
  bot is read from the bot, not copied into the thread's row and reconciled at start.
- **Live state gets an intent with an id and a state machine.** The id lets a new host find what was asked; the state
  machine says what is left to do.

## The mechanism

### `Durable`: one interface for every piece of handoff state

```rust
/// State a new host restores, written as it changes.
pub(crate) trait Durable: Serialize + DeserializeOwned {
    /// The kind's name, its table key prefix: `actor`, `action`, `outbox`, ….
    const KIND: &'static str;
    /// Bumped on every change to the stored shape.
    const VERSION: u32;
    /// Upgrades a stored value from `from` to `from + 1`; one arm per past version, never removed while a released
    /// host can still have written it.
    fn upgrade(from: u32, value: serde_json::Value) -> Result<serde_json::Value>;
}
```

- **Storage.** A `durable(kind TEXT, key TEXT, version INTEGER, value TEXT, rev INTEGER, PRIMARY KEY(kind, key))`
  table for the per-key state that today sits in `kv` (actor rows, ceilings, the network outbox's index). Stored
  actions get their own table ([below](#approval-cards-as-stored-actions)), because they are queried by status. Rows
  that already live in their own tables (`entries`, `workflow_*`, the task box) adopt the `Durable` versioning only
  where they hold a JSON blob.
- **Writes** go through `Store::put<D: Durable>(key, &D)` and `Store::put_with(tx, …)`, so a state change and the entry it
  causes are saved in one transaction (as `update_entries_kv` already does for entries and kv).
- **Reads.** `Store::get<D: Durable>(key) -> Result<Option<D>>` runs the upgrade chain from the stored version. **A row
  that won't decode is an error that is logged and reported** (`handoff_restore_failed`, `kind`, `version`), never
  `None`. A row whose version is **newer** than this host knows (a downgrade) is left in place, unread, and reported;
  the host goes on without it, as it does without a record today.
- **Debounce.** Turn text streams. The streamed segment (`seg`) is already flushed to its entry every few hundred ms
  (`Seg::Open` `flushed`), and the actor row is written at the same points, not per chunk. Fields that change per
  chunk stay in the entry, and the actor row only names the entry.

### Restore order at host start

1. Open the database and run migrations (`schema.rs`, as today).
2. **Read every durable kind and upgrade it**, before any actor or service starts. A kind that fails is reported and
   treated as empty, and only for that key.
3. **Shims.** `Adoptions::restore` reads each actor row's socket and stops every shim none names (as today, from the
   new rows), with whatever the [record beside a socket](../architecture/agent-shim.md#no-agent-left-behind) still names.
   The record needs no field in the row: its path follows from `socket`. An agent that can't be adopted is stopped the
   same way, before its turn resumes.
4. **Stored actions.** Re-open the cards of actions still `pending` (new: instead of `expire_pending` expiring them).
   `approved` actions that never reached `done` are resumed per the [execution rules](#approval-cards-as-stored-actions).
5. **Queues.** Queued user messages stay `queued` and are handed to their actor (new: instead of `failed`).
6. **Services** that already restore themselves: routines, workflows `recover`, dev servers `scan::resume`, work
   `pick_up`, team `restart`, calls `rewatch`.
7. **Actors**, each taking its row (`take_over`, `take_idle`) or resuming as today.

`expire_pending` becomes the narrow rule it should be: only what can't be honored (a card whose agent is gone and
won't be re-asked) is expired, with the reason.

### Every field classified, checked by the compiler

A derive macro (`#[derive(Handoff)]`, in a small `host/crates/handoff-derive`) on `Actor` and `Conn` requires each field
to carry one attribute: `#[handoff(durable)]`, `#[handoff(derived = "how")]`, `#[handoff(live = "intent")]`. A field
without one is a compile error whose message names the three choices and links this page. `durable` fields are
generated into the actor row's struct, so adding `#[handoff(durable)]` is the whole change: the row, its write, its
read. The bug class of #948 (a new `Conn` field never reaching the record) can't be written.

The same rule for state outside the actor (hub services, `chat/team`, `network`) is a `tools/repo-lint.mjs` check: a
`Mutex`/`RwLock`/`DashMap` field on a type registered as host state (`Hub`, and each service struct listed in the lint's
table) needs a `// handoff: derived|durable|live — why` comment, and `durable` needs a `Durable` impl named after it.

## Approval cards as stored actions

An approval card stops being a future and becomes a row:

```
actions(id TEXT PRIMARY KEY, bot TEXT, kind TEXT, version INTEGER, payload TEXT,
        state TEXT, card TEXT, call TEXT UNIQUE, hash TEXT, data_rev INTEGER,
        result TEXT, created INTEGER, updated INTEGER, deadline INTEGER)
```

- **State machine:** `pending → approved → executing → done`, or `pending → denied`, or `pending → expired`, or
  `executing → failed`. Each transition is one `UPDATE … WHERE state = <from>`, so two hosts (or a double tap) can't both
  move it.
- **The MCP call becomes submit, then wait.** `own_action::approve` inserts the row (`call` = a key the bridge
  makes fresh for each tool call, a random UUID, and reuses only when it retries that same call; never the MCP
  request id, which each connection numbers on its own, so two bots' calls could share one). A call retried after a
  restart finds its row instead of making a second card. It shows the card, then waits on the
  row. The bridge's `host_call` treats a reset connection like a refused one for this method: it reconnects and waits
  on the same `call` (`awaitAction`), until the row is final or the deadline passes. A tool call made a moment before
  the restart gets its answer from the next host.
- **Executing what was approved:**
  - **Local database actions** (a team change, a routine, a setting) run in the same SQLite transaction that marks
    the row `done`. Either both happened or neither did, and a new host finding it `approved` runs it once.
  - **External effects** (starting a dev server, a connector call, anything outside the database) carry an
    idempotency key (the action id). The row moves to `executing` before the effect and `done` after it. A host
    finding `executing` checks the effect by that key (a dev server named by its action id already running) before it
    tries again. An effect that can't be checked ends `failed` with "interrupted by a host restart; check before
    retrying", never a silent second run.
  - **Stale approvals.** `hash` is the content hash of what the card showed, and `data_rev` is the `rev` of the data it
    changes. At execution, a changed target (the team edited meanwhile, the routine deleted) ends `failed` with why,
    instead of applying an approval to something the user didn't see.
- **Deadline.** The 270 s `APPROVAL_TIMEOUT` exists because Codex gives up on an MCP call at 300 s. It stays as the
  call's wait. When the call gives up, the row is `expired` and the agent's tool result says so. The card isn't left
  open for an answer nobody waits on.
- **The agent's own permission requests** use the same table with `kind: agent_permission` and the JSON-RPC request as
  payload. The effect is answering the agent. On restart, the card row stays `pending` and keeps its entry id. When the
  shim re-sends the request, the new host matches it by `(session, toolCallId)` and binds it to the existing card
  instead of making a new one. An answer given while no host held the agent (impossible today; later from a phone
  against a cloud relay) would be delivered on attach.
- **Questions** (`asked`, elicitations) and `request_decision` cards follow the same table. A `request_decision` card
  has no live caller at all (it already returns at once), so it simply stops being expired at start.

## How today's pieces move onto it

Per AGENTS.md, nothing old is kept alongside: each step replaces its predecessor in the same change. An old host's
record is read once through an upgrade arm, then deleted.

| Today | Becomes |
| --- | --- |
| `Kept` written at shutdown into `kv agent.kept.<bot>` | The actor row (`Durable` kind `actor`), written as it changes; `socket` written as the agent starts and `ack` with each state write; the shutdown write adds only the final `ack` as the host detaches. Version 1's upgrade arm reads an `agent.kept.*` row from a host before the change, then removes it |
| `turn.inflight.<bot>` string mark | A field of the actor row (`turn: {started, follow_up, origin}`); `origin` also carries `host_turn`/`task_source`, so a resumed turn knows what it was |
| `#[serde(default)]` on new `Kept` fields | `VERSION` + an `upgrade` arm per change |
| `Conn::modes_unread` (a record from before #948) | An upgrade arm that marks modes unknown. It stays only as long as a released host can have written such a record |
| `expire_pending` expiring every card and failing every queued message | Restore step 4–5; `expire_pending` keeps only cards whose asker is gone |
| `Answer::Codync(oneshot)`, workflows' `confirm` | Stored actions |
| `idle_tie` → `Tie::Card` for every card | Gone for the agent's own requests (phase 1); for Codync's own once they are stored actions (phase 2) |
| Per-feature kv families (`fallback.*`, `context.*`, `compaction.*`, `cache.life.*`, `network_*`, …) | Moved kind by kind, each with a round-trip test (phase 4); the ones already behaving (routines, workflows, dev servers) only adopt the versioning |

The shim's own protocol (`crates/agent/src/shim.rs`, `VERSION = 1`) is not part of this. It is a wire protocol
between two processes of the same build, already versioned.

## Tests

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

## Rollout

Each phase is its own PR into `dev`, through after-code-change.

0. **Prove the gaps. Built** (`host/tests/handoff_e2e.rs`): queued messages handed on, a stop ties the agent and
   clears the in-flight mark, `Tie::Ceiling`, group chats aligned as they sync, `stale` with `freer`. The question
   re-asked as a new card is phase 1's. As planned: Add `agent_kept_e2e` tests that fail on today's code for each † row above: queued message
   failed, stop forgotten, rewind dropped, ceiling lost, question re-asked as a new card. Look into the 3,865
   `approvals_sync_failed` `stale`. Fix the docs that disagree with the code (agent-shim's idle list lacks `Cancel`,
   `Opening`, `spent`; its dev-server and MCP-in-flight lines; `chat-messages.md` on questions). The quick ties that
   close a real loss right away (a stop, rewind or ceiling ties the agent to the host) land here.
1. **First small step: agent-sent cards handed over. Built.** Found while building it: an idle agent never holds a
   card of its own (outside a turn its requests are answered at once, `answer_background`, and a turn's end expires
   its cards), so the `Tie::Card` rows above only ever came from Codync's own approvals; the visible loss was mid-turn,
   the old card reading expired beside the new one. Built: `idle_tie` counts only `Answer::Codync` cards; the leaving
   host records the agent's waiting cards (`Kept::cards`), and the next host, once it has taken the agent over, marks
   them `askedAgain` (status stays `expired`, so older apps still read them as expired: no `minApp` raise; new apps
   say "Asked again below"); a crash or a failed take-over leaves them plainly expired (`agent_kept_e2e`). As planned:
   - `idle_tie` stops returning `Tie::Card` for `Answer::Agent` permissions and for agent questions. Codync's own
     approvals still tie until phase 2.
   - At start, the old card is marked **void** ("asked again below", a new status clients show like `expired`, no
     action left) instead of expired. The shim's re-sent request makes the new card, as it already does mid-turn.
   - Test: idle agent with background work and a pending permission. Restart cleanly, and again with SIGKILL of the
     host after detach. The agent and its work survive, one live card, the old one void, and the answer reaches the
     agent.
   - This uses no new mechanism, so it ships alone. Binding the re-sent request to the same card (no void) comes with
     phase 2's table.
2. **Stored actions.** The `actions` table, `own_action::approve` and the workflows' `confirm` on it, `awaitAction` in
   the bridge, agent permissions and questions bound to their existing card, `expire_pending` narrowed. Kill harness
   rows for every action state.
3. **The actor row.** `Durable`, the `durable` table, `#[derive(Handoff)]` on `Actor`/`Conn`, `Kept` and
   `turn.inflight` replaced, the queue persisted. Written as state changes, so a crashed host's agent can be adopted.
   The shim keeps an agent on a crash ([decision 1](#decisions)).
4. **Everything else**, kind by kind: ceilings, remote waits, assistant replies, memory write credit, the network
   outbox and dedupe, sign-ins in progress (short-lived, with expiry), the remaining kv families onto `Durable`. The
   repo lint for hub service state turns on once the table of registered types is complete.

## Risks

- **Write volume.** Writing on change adds SQLite writes on hot paths (streaming, tool updates). Mitigation: the actor
  row is written at the existing flush points, never per chunk; measure the `turn usage`-sized turns before and after,
  and keep WAL.
- **`synchronous=NORMAL` can lose the last commits on a power loss** (never on a process crash, with WAL). Accepted: a
  power loss also stops the agents, and the turn resumes the old way. The risk that matters is an external effect done
  while its `done` was lost; the `executing` check by idempotency key covers it.
- **Adopting after a crash revives a half-written state.** A row written mid-change could describe a moment that never
  finished. Each write is one transaction, and the row always describes a state the actor was in; restore validates
  (the shim's `Hello` pid and `ack` must match), else stops the agent and resumes the old way, as an `unreadable` record
  does today.
- **Two hosts.** A host that looks crashed but still runs (hung) and a new one could both act. The data folder's lock
  (`service/mod.rs`, "another codync-host is already running") keeps a second host from starting, and every action
  transition is a compare-and-set, so even then an action can't run twice.
- **Downgrades.** A host older than the newest row it finds leaves it unread. Codync never ships a downgrade on
  purpose, but a user reinstalling an older build loses handoff state for that restart, as today.
- **Scope creep.** "Everything in RAM" is about 70 actor fields and 30 services. The classification makes most of them
  derived; only phase 1–3 are needed to fix today's losses. Phase 4 can stop wherever the data says losses stop.

## Decisions

Made by the owner on 2026-12-12 ("幫我實作都使用你的建議就好": every recommendation taken).

1. **The shim keeps an agent when its host crashes**, from phase 3. On any disconnect, not only `Detach`, it waits up
   to 10 minutes (as `UNATTENDED` does) for a host to attach, then stops the agent. Writing state as it changes is what
   lets the next host adopt from the database.
2. **A stale approval fails with why.** When the target changed between the card and its execution (`hash` or
   `data_rev` differ: the team edited, the routine deleted), the action ends `failed` saying what changed. The card is
   not shown again.
3. **An external effect that can't be checked ends `failed`** with "interrupted by a host restart; check before
   retrying", and the user is asked to check. It is never run again on its own.
4. **Phase 1's old card is marked void** beside the new card the re-sent request makes. It ships first, with no new
   mechanism; keeping the same card waits for phase 2's table. Built as `askedAgain` on an `expired` card rather than
   a new status, so older apps still read it as expired.
5. **Fields are classified by a derive macro** (`#[derive(Handoff)]`): the build fails on an actor field without a
   class.
