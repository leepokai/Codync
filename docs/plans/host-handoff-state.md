# Host handoff state: the database as the source of truth

**Status: approved** (2026-12-12; the owner approved the design and every recommendation, see
[decisions](#decisions)). Phases 0 through 3 are **Built**. Phase 4 is not built yet. The owner asked for the host's in-memory working state to be recorded through one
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
  retries only a connection that never opened, so a call in flight fails (the bridge says it may have been done and how
  to check, `mcp/unanswered.rs`), and at the
  next start `expire_pending` marks the card expired. (Phase 2a made them stored actions.)
- **The idle rule ties an agent to the old host when a card waits.** `idle_tie` returns `Tie::Card` for any pending
  card or question, so that agent stops with the host, even when the card is the agent's own `session/request_permission`.
  The shim already re-sends that request to the next host (it does so mid-turn today, `agent_kept_e2e.rs`). Phase 1
  narrowed the rule to Codync's own approvals (`Answer::Codync`); phase 2a removed `Tie::Card`.

### What is lost on a restart today

From the inventory (code read 2026-12-12; items marked † are read from the code and not yet shown by a test, so phase 0
proves them first):

| Lost | Why | Seen |
| --- | --- | --- |
| A message the user queued behind a running turn is marked **failed**, even when the agent and its turn are kept | `Hub::start` → `expire_pending` fails every `user` entry `status: queued` before any actor starts; the queue itself (`Actor::queue`) is memory | `handoff_e2e`; fixed in phase 0 |
| Every open card: the agent's permission requests, its questions, `request_decision` cards, plan-start cards, Codync's own approvals | `expire_pending` expires them all; mid-turn the shim re-asks the agent's requests and a **new** card appears, the old one shows expired (since phase 1 it reads "Asked again below", `askedAgain`) | code + `agent_kept_e2e` |
| An idle agent with a card waiting, and everything it ran in the background | `idle_tie` → `Tie::Card`; since phase 1 only Codync's own approvals (`Answer::Codync`) tie | `turn_kept` `failed` `card`: 0 in the last 30 days, so rare; `Tie::Card` gone in phase 2a |
| Codync's own approval in flight (dev server, team change, workflow confirm) | the `oneshot` and the HTTP call die with the process | code; stored actions in phase 2a |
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

- **Storage.** A `durable(kind TEXT, key TEXT, version INTEGER, value TEXT, PRIMARY KEY(kind, key))`
  table (no `rev`: clients never sync these rows) for the per-key state that today sits in `kv` (actor rows, ceilings, the network outbox's index). Stored
  actions get their own table ([below](#approval-cards-as-stored-actions)), because they are queried by status. Rows
  that already live in their own tables (`entries`, `workflow_*`, the task box) adopt the `Durable` versioning only
  where they hold a JSON blob.
- **Writes** go through `Store::put<D: Durable>(key, Option<&D>)` (none deletes), and a `Put` handed to
  `update_entries_kv`, so a state change and the entry it causes are saved in one transaction.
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
without one is a compile error whose message names the three choices and links this page. Built differently from
the first draft: `durable` fields are not generated into the row's struct, because they don't map one to one (`seg` is
an enum stored as the open segment, `modes` a per-session map stored as the kept session's, the cards three maps
stored as one list). The derive lists them (`HANDOFF_DURABLE`, in test builds), and a test
(`adopt::tests::every_durable_field_has_its_place_in_a_row`) fails when a durable field has no place in a row, or a
row key is filled by nothing. The bug class of #948 (a new `Conn` field never reaching the record) can't be written:
an unclassified field doesn't build, and a durable one without its row fails the test.

The same rule for state outside the actor (hub services, `chat/team`, `network`) is a `tools/repo-lint.mjs` check: a
`Mutex`/`RwLock`/`DashMap` field on a type registered as host state (`Hub`, and each service struct listed in the lint's
table) needs a `// handoff: derived|durable|live — why` comment, and `durable` needs a `Durable` impl named after it.

## Approval cards as stored actions

An approval card stops being a future and becomes a row (`host/src/store/actions.rs`, `host/src/actions/`):

```
actions(id TEXT PRIMARY KEY, bot TEXT, call TEXT UNIQUE, kind TEXT, version INTEGER, payload TEXT, access TEXT,
        state TEXT, card TEXT, result TEXT, created INTEGER, updated INTEGER, deadline INTEGER)
```

- **State machine:** `pending → approved → executing → done`, or `pending → denied`, or `pending → expired`, or
  `approved | executing → failed`. Each transition is one `UPDATE … WHERE state = <from>`, in the same transaction
  as the card entry it changes, so two hosts (or a double tap) can't both move it.
- **Which actions.** Codync's own approvals: starting a dev server, a team change (`create_bot`, `update_bot`), and a
  workflow's save, create or run. `workflows::confirm` didn't go through `own_action::approve` before (it always asks,
  whatever the mode); it now goes through the same submit and wait, still always asking.
- **Ask, then wait.** `actions::ask` checks the gate (`Ceilings::own_action`; the workflows always ask), inserts the row
  with the turn's held level (`hub.ceilings.held(bot).access()`, its word only), has the bot's actor post the card
  (`data.action` names the row), and waits on the row. `call` is a key the bridge makes fresh for each tool call (a
  random UUID, never the MCP request id, which each connection numbers on its own). A call retried with its key finds
  its row **before** the gate runs again: ceilings are memory, so a recomputed gate could say the mode asks nothing.
- **A press goes to the row, not the actor.** `side::cards::press` sends a card with `action` to `actions::press`:
  compare-and-set, then the waiters are woken. It works after a restart, when no actor holds the card.
- **The bridge waits across a restart.** The `codync-host mcp` bridge sends `callId` with every tool call. When the
  answer breaks off after the request went out, it asks `awaitAction {callId}` (which waits through a host that isn't
  listening yet, as `host_call` does) and returns the row's result. Only when no row has that key does it fall back to
  the unanswered text (`mcp/unanswered.rs`, #1195). `awaitAction` only reads, and only the row's own bot may read it.
- **Executing what was approved: prepare, approve, execute(payload).** The handler's locals die with a host, so each
  kind's payload carries everything its execution needs, and the result goes into the row; the live call and a
  restored one read the same result. Execution starts on the press, not in the waiting handler.
  - **Ids come before the card.** A new bot's id (`with_defaults`), a workflow run's request key (the action id;
    `run::start` returns the existing run for a key it has seen).
  - **A host finding `executing`** checks the effect where it can: the dev server for that folder and command
    running (`DevServers::same`), the new bot present, the run with that key. Anything else ends `failed` with
    "interrupted by a host restart; check before retrying" ([decision 3](#decisions)).
  - **Stale approvals** reuse the checks each kind already has, kept in the payload: the team's `Seen` and roster
    (`chat/manage/writes.rs`), a workflow's `baseRevision`. A changed target ends `failed` saying what changed
    ([decision 2](#decisions)). This replaces the `hash`/`data_rev` columns.
- **Deadline.** The row's `deadline` is wall-clock time, 270 s (`APPROVAL_TIMEOUT`, under Codex's 300 s call limit)
  from the call's start, and stays that across a restart. When it passes with the row `pending`, the row and its card
  expire and the call says so. A turn that ends or is stopped expires its bot's pending rows too.
- **The level is stored, never re-derived.** A row whose `access` word can't be read fails instead of running. A
  restart never approves anything: only the user's press moves a row to `approved`.
- **The agent's own permission requests and questions** stay with the shim, which sends them again to the next host
  (they are not rows: the shim already holds the request, and storing it would be a second copy). The cards the leaving
  host records (`Kept::cards`) stay `pending` at start; when the shim sends a request again, the new host matches it to
  its card by `toolCallId` (a question: by its JSON-RPC params) and binds it, **before** the bot's mode or ceiling may
  answer it, so no new card appears and no request is approved by itself. A card no request comes back for once the
  take-over is done, or a take-over that fails, expires with the reason.
- **`request_decision` cards** have no live caller (the call returns at once), so they stop being expired at start:
  the bot's actor takes back its open card from the chat when it starts (`open_card`), and a press answers it as its
  next message. A plan-start card is answered by the host alone (`plan::start::answer`), so it stays open too.

### What a restart does to each card

Since phase 3(b) the shim keeps an agent through a crash too, and the next host takes it over from its actor row, so a
SIGKILL whose take-over works does what the first column says. The last column is a crash whose take-over fails (no
row, an unreadable one, or no host back within 10 minutes): the agent is stopped and its card has nobody waiting.

| Card or action state | Restart or crash, agent kept | Clean restart, take-over fails | Crash, take-over fails |
| --- | --- | --- | --- |
| Codync approval `pending` | stays open; the bridge's `awaitAction` gets the answer | expires: "the host restarted and the call ended" | expires, same reason |
| Codync approval `approved` (not run yet) | runs once; the bridge gets the result | runs once; the result stays in the row | runs once |
| Codync approval `executing` | checked by its key: `done`, or `failed` "interrupted by a host restart; check before retrying" | same | same |
| Agent's permission request | the same card stays open and is bound to the re-sent request | expires | expires |
| Agent's question (elicitation) | the same card stays open and is bound | expires | expires |
| `request_decision` | stays open; a press is the bot's next message | same | same |
| Plan-start card | stays open | same | same |
| A thread's card (in its bot's chat) | as its kind above; a press reaches the thread or its row | as its kind | as its kind |

## How today's pieces move onto it

Per AGENTS.md, nothing old is kept alongside: each step replaces its predecessor in the same change. An old host's
record is read once through an upgrade arm, then deleted.

| Today | Becomes |
| --- | --- |
| `Kept` written at shutdown into `kv agent.kept.<bot>` | The actor row (`Durable` kind `actor`), written as it changes; `socket` written as the agent starts and `ack` with each state write; the shutdown write adds only the final `ack` as the host detaches. An `agent.kept.*` kv row from an older host becomes a version 0 row at open (`store::durable::import_kv`), and the upgrade arm reads it unless it lacks the session's modes or cards, which the next host can't stand in for: then the agent is stopped and its turn resumed the old way |
| `turn.inflight.<bot>` string mark | Its own row (`Durable` kind `turn`, `{started, follow_up, hold, own_row}`), not a field of the actor row: entry writes save it in their own transaction (a relayed reply, a turn waiting to go out again), and an agent without a shim (Windows) has a turn but no actor row. `task_source` is read again from the thread's task as the turn is taken over; an older host's mark is version 0 |
| `#[serde(default)]` on new `Kept` fields | `VERSION` + an `upgrade` arm per change |
| `Conn::modes_unread` (a record from before #948) | Gone: the upgrade arm refuses such a record, so its agent is stopped and the turn resumed (`approvals_sync_failed` `unread` went with it) |
| `expire_pending` expiring every card and failing every queued message | Restore step 4–5; `expire_pending` keeps only cards whose asker is gone |
| `Answer::Codync(oneshot)`, `Cmd::Approve`, workflows' `confirm` | Stored actions (`actions::ask`) |
| `idle_tie` → `Tie::Card` for every card | Gone for the agent's own requests (phase 1); for Codync's own once they are stored actions (phase 2) |
| Per-feature kv families (`fallback.*`, `context.*`, `compaction.*`, `cache.*`, `network_*`, …) | Moved kind by kind, each with a round-trip test (phase 4); the ones already behaving (routines, workflows, dev servers) only adopt the versioning |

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
2. **Stored actions.** Three pull requests, each narrowing `expire_pending` only for the kind it makes answerable:
   (a) the `actions` table, Codync's own approvals and the workflows' `confirm` on it, presses routed to the row,
   `awaitAction` in the bridge, `Tie::Card` gone; (b) the agent's permission requests and questions bound to their
   existing card (`askedAgain` is no longer written; clients keep reading it from older hosts); (c) `request_decision`
   and plan-start cards kept open, and this page marked Built. Kill harness rows for every action state and card kind
   above, clean and SIGKILL.
   **(a) Built** (`host/src/actions/`, `host/src/store/actions.rs`). Found while building it:
   - A call the agent cancels (its MCP server drops it) still expires its card, as before: a guard expires the row
     when the waiting call is dropped, unless the host is stopping (`Hub::is_stopping`; a clean stop ends the process
     without dropping its handlers anyway), so a kept agent's card survives.
   - The actor writes the card's id into the row before the call hears of it, so an expiry in between closes the card.
     It links only a row still `pending` (`actions::link_card`), or one whose card the user pressed before the link (the
     card shows first; the press links it in the same transaction): a card whose call was dropped while it went up is
     closed as expired, and an expiry that read its row before the link closes the card it then finds. A host killed
     before that close leaves the card open on an ended action: the next start closes it.
   - The bridge asks `awaitAction` whether the answer breaks off before the response arrives or partway through its
     body.
   - A turn that ends expires its bot's pending rows; an actor that stops without keeping its agent expires them as
     "the host restarted"; a failed or unclaimed take-over does the same.
   - A kept agent's test host comes back on its port (`Host::restart_on_same_port`), as an installed host does: the
     bridge's `--port` is fixed.
   - The kill harness (`handoff_e2e`, clean and SIGKILL) leaves a dev server's action `pending`, `approved` or
     `executing` (the last two set in the database between the hosts, its card answered as a press leaves it) and
     checks what the next host does; `actions::tests` covers the same states and the stale, denied, cancelled and
     unreadable-level cases on a test hub.
   - Approved and executing actions found at start are read before a press can move any (`actions::restore`) and run
     once the bots' actors are up (`Resume::run`), each after what it reads is loaded: a dev server's for the saved
     servers (`DevServers::restored`), which come back in the background after `Hub::start`.
   - Limit: only a dev server start (its folder and command), a `create_bot` (its id, made before the card) and a
     workflow run (its request key) can be checked after a cut-off (`actions::exec::check`). An `update_bot` or a
     workflow save cut off while it ran always fails "interrupted by a host restart; check before retrying", even when
     it finished.
   - A row whose payload `version` this host doesn't know fails rather than runs.
   - A failure nobody waits on any more (a restored run) leaves an error notice where its card is.
   **(b) and (c) Built** together in one pull request: both narrow `expire_pending` (`Store::expire_pending_but`) and
   share its tests.
   - The agent's own cards stay open at start when their agent is kept (`Adoptions::cards`); the re-sent request
     binds to its card in `agent/bot/kept_cards.rs` before `approves_agent_requests` or a ceiling may answer it (a
     permission by `toolCallId`, a question by a hash of its parameters kept on the card as `request`). A card no
     request comes back to within 10 s of the take-over expires, and so do all of them on a failed or unclaimed
     take-over (`card_kept` replaces `card_asked_again`). A kept actor that stops again leaves its cards open
     instead of expiring them.
   - `request_decision` cards carry `asker: tool` and stay open; the actor takes its open card back as it starts
     (`Actor::reopen_card`), outside any turn of its own, so the next question replaces it. A card from a host before
     this change has no `asker` and still expires once. Plan start cards stay open; `plan_work_answered` `restart` is
     gone.
   - A press on a kept card before its request comes back is held and given to it as it binds (the first press
     stands; a question's choice is checked first); a user message typed where a kept question waits, after its card,
     answers it as it binds. A held press goes with its card when no request comes back.
   - A thread no actor starts for at host start (its task cut off, or ended) can't take a press, so its
     `request_decision` cards expire there (`decision::expire_idle`); a task started again asks on a new card.
   - Found while building it: a host killed after posting a Codync approval card but before linking it to its action
     left the card waiting on nothing; `actions::restore` now links such cards (`Store::open_action_cards`) or closes
     them when their action no longer waits.
   - Not covered end to end: a plan start card across a restart (unit test only), and the held press (unit test: an
     end-to-end press always lands after the bind).
3. **The actor row.** `Durable`, the `durable` table, `#[derive(Handoff)]` on `Actor`/`Conn`, `Kept` and
   `turn.inflight` replaced, the queue persisted. Written as state changes, so a crashed host's agent can be adopted.
   The shim keeps an agent on a crash ([decision 1](#decisions)). Three pull requests:
   (a) the mechanism with today's behavior, (b) the crash take-over, (c) bot-to-bot requests carried across it.
   **(a) Built** (`host/src/store/durable.rs`, `host/crates/handoff-derive`):
   - The `durable` table and `Durable` trait; `Kept` is the `actor` kind and the turn mark the `turn` kind, each
     version with a stored sample (`host/tests/fixtures/durable/<kind>/v<N>.json`) read back whole by a test (`turn` is
     at version 2, without version 1's `hold.away`).
   - Older hosts' kv rows become version 0 rows as the database opens (a range over the kv key, so it costs nothing
     when there are none) and the kv rows go; the upgrade arms read them on the first start after the update.
   - A row that doesn't read is reported (`handoff_restore_failed`) and let go, its agent stopped; a newer host's row
     stays.
   - Every field of `Actor` and `Conn` is classified. Classifying them found four the take-over dropped:
     the user's words for the turn's memory notes, the messages it answers, all the entries it started with, and the
     voice call it answers; the actor row carries them now.
   - The queue: only the user's queued messages needed persisting, and phase 0 did it (queued entries handed to the
     actor at start). The other queued kinds are queued again by their owners (follow-ups, `work::pick_up`,
     `workflows::recover`, team `restart`), so `Actor::queue` is derived.
   **(b) Built**: a crashed host's agent is taken over like a cleanly stopped one's.
   - The shim keeps its agent on any disconnect, not only `Detach`, for 10 minutes ([decision 1](#decisions)); only a
     `Kill` frame stops it. A host's link dropped without letting the agent go sends `Kill` (else a host's own drop
     would leave the agent running 10 minutes).
   - The actor row (`actor` version 5; version 1 upgrades with `running: false`, version 2 with no limit notice held back,
     version 3 without the session's model, version 4 without launch isolation) is written as it changes: at the 300
     ms tick, after a line or command that changes its shape (tie, tools, segment, plan, cards, sent messages, last
     text), before and after a prompt goes out, as a turn ends (before the bot reads as idle), and when a turn is
     cancelled. Only after the write does the host `ack` the shim, so the row always covers every line acked. While a
     turn's prompt is answered but its end isn't written, earlier updates still checkpoint and ack while the prompt
     answer line itself stays held in the shim until `finish_turn`.
   - A tied agent has no row (not a tie stored in the row): the next host finds none and stops it the way #1189 does,
     then resumes the turn. A steer deletes the row before it sends; a crash in that moment stops the agent and resumes.
   - The shim's `Hello` carries `acked`, how far the last host acked; a row behind it isn't adopted (the agent is
     stopped and the turn resumed).
   - `turn_kept` `adopted` says `crash` when the agent came from a host that didn't stop cleanly.
   - Tests (`agent_kept_e2e`, `handoff_e2e`, `orphan_agents_e2e`, run with a clean stop and a SIGKILL): a turn goes on
     in the same agent, a watchdog abort (`CODYNC_WATCHDOG_TEST_HANG`), a reply streaming as the host is killed shows
     every chunk once, a permission card and an idle agent's background command carry over, a queued message is
     handed on, a stopped turn stays stopped, a usage limit still moves to the fallback, six bots taken over at once,
     no host for longer than the shim waits (`CODYNC_SHIM_UNATTENDED_SECS`, debug builds) stops the agent and resumes
     the turn, and a second host refuses to start while a hung one (SIGSTOP) still runs; a held turn stays held across a
     crash (`local_rule_e2e`); a row of another agent, unreadable or from a newer host stops its agent after a crash
     too; and an older host's `kv` records are taken over on the first start after the update (one from before the
     session's modes were kept stops its agent first, then the turn resumes).
   - An entry and the actor row are separate writes. A host killed between them leaves the line unacked and the next
     host reads it again, so the entry a line makes (reply text, a thought, a tool call, a plan) has an id made of its
     shim, line number and kind (`Acp::line`, `Actor::add_said`): the line finds it instead of adding a second. An approval
     card in that window would still be shown again, the first expiring as the host starts (read from the code, not
     shown by a test).
   - Write volume, measured on one host (SQLite triggers counting `durable` writes): a 5 s turn streaming 155 chunks
     with 7 tool calls writes 30 actor rows (and 2 turn rows); a quiet 5 s turn writes 6. Every write is one row by key;
     nothing scans a table.
   - Windows has no shim: its agents stop with the host and their turns resume, as before.
   **(c) Built: local bot-to-bot requests and replies**: [unified conversations](../features/conversations.md) now
   run these on a side session. Keep the request or reply identity and hold in the actor row. Restore its sender's
   wait before replay, without sending the prompt or delivering the reply twice. Check the rule and floor again,
   refusing a changed hold in either direction. Keep ordinary chats' and threads' `Inflight.hold` and `RowLowered`
   checks. Other room turns and remote waits keep their existing restart behavior.
   In one local exchange at Ask, SQLite triggers counted four inserts or updates of a side actor row across the
   request and reply, including one up to the first prompt and none in the next five quiet seconds. Before (c)
   these turns had no actor row (`Tie::NotResumable`).
4. **Everything else**, kind by kind: ceilings, remote waits, assistant replies, memory write credit, the network
   outbox and dedupe, sign-ins in progress (short-lived, with expiry), the remaining kv families onto `Durable`. The
   repo lint for hub service state turns on once the table of registered types is complete.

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

## Decisions

Made by the owner on 2026-12-12 ("幫我實作都使用你的建議就好": every recommendation taken).

1. **The shim keeps an agent when its host crashes**, from phase 3. On any disconnect, not only `Detach`, it waits up
   to 10 minutes (as `UNATTENDED` does) for a host to attach, then stops the agent. Writing state as it changes is what
   lets the next host adopt from the database.
2. **A stale approval fails with why.** When the target changed between the card and its execution (the checks each
   kind already had, kept in its payload: the team's `Seen` and roster, a workflow's `baseRevision`), the action ends
   `failed` saying what changed. The card is
   not shown again.
3. **An external effect that can't be checked ends `failed`** with "interrupted by a host restart; check before
   retrying", and the user is asked to check. It is never run again on its own.
4. **Phase 1's old card is marked void** beside the new card the re-sent request makes. It ships first, with no new
   mechanism; keeping the same card waits for phase 2's table. Built as `askedAgain` on an `expired` card rather than
   a new status, so older apps still read it as expired.
5. **Fields are classified by a derive macro** (`#[derive(Handoff)]`): the build fails on an actor field without a
   class.
