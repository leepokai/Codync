---
description: Read when you change what an earlier phase of the host handoff built and need what was found while building it, its limits or its measured write volume.
---
# What each phase built and found

Phases 0 to 3, 2026-12-12 to 2026-12-21. How it works now: [agents that outlive a host restart](../../architecture/agent-shim.md), [the rows](../../architecture/agent-shim/handoff-state.md), [stored actions](../../architecture/agent-shim/stored-actions.md).

## Contents

- [The phases](#the-phases)
- [How today's pieces move onto it](#how-todays-pieces-move-onto-it)

## The phases

0. **Prove the gaps. Built** (`host/tests/handoff_e2e.rs`): queued messages handed on, a stop ties the agent and
   clears the in-flight mark, `Tie::Ceiling`, group chats aligned as they sync, `stale` with `freer`. The question
   re-asked as a new card is phase 1's. As planned: Add `agent_kept_e2e` tests that fail on today's code for each † row above: queued message
   failed, stop forgotten, rewind dropped, ceiling lost, question re-asked as a new card. Look into the 3,865
   `approvals_sync_failed` `stale`. Fix the docs that disagree with the code (agent-shim's idle list lacks `Cancel`,
   `Opening`, `spent`; its dev-server and MCP-in-flight lines; `chat-messages.md` on questions). The quick ties that
   close a real loss right away (a stop, rewind or ceiling ties the agent to the host) land here.
1. **First small step: agent-sent cards handed over. Built.** Found while building it: an idle agent never holds a
   card of its own (outside a turn its requests are answered at once, `answer_background`, and a turn's end expires
   its cards), so the `Tie::Card` rows of [what was lost](what-was-lost.md) only ever came from Codync's own approvals; the visible loss was mid-turn,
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
   **(a) Built** (`host/src/actions/`, `host/src/store/actions.rs`). What it found is under [at the edges](../../architecture/agent-shim/stored-actions.md#at-the-edges). Its tests:
   - A kept agent's test host comes back on its port (`Host::restart_on_same_port`), as an installed host does: the
     bridge's `--port` is fixed.
   - The kill harness (`handoff_e2e`, clean and SIGKILL) leaves a dev server's action `pending`, `approved` or
     `executing` (the last two set in the database between the hosts, its card answered as a press leaves it) and
     checks what the next host does; `actions::tests` covers the same states and the stale, denied, cancelled and
     unreadable-level cases on a test hub.
   **(b) and (c) Built** together in one pull request: both narrow `expire_pending` (`Store::expire_pending_but`) and
   share its tests.
   - The agent's own cards stay open at start when their agent is kept (`Adoptions::cards`); the re-sent request
     binds to its card in `agent/bot/kept_cards.rs` before `approves_agent_requests` or a ceiling may answer it (a
     permission by `toolCallId` and its JSON-RPC id, a question by a hash of its parameters, each kept on the card as
     `request`). A card no request comes back to within 10 s of the take-over expires, and so do all of them on a
     failed or unclaimed take-over (`card_kept` replaces `card_asked_again`). A kept actor that stops again leaves its cards open
     instead of expiring them.
   - `request_decision` cards carry `asker: tool` and stay open; the actor takes its open card back as it starts
     (`Actor::reopen_card`), outside any turn of its own, so the next question replaces it. A card from a host before
     this change has no `asker` and still expires once. Plan start cards stay open; `plan_work_answered` `restart` is
     gone.
   - Found while building it: a host killed after posting a Codync approval card but before linking it to its action
     left the card waiting on nothing; `actions::restore` now links such cards (`Store::open_action_cards`) or closes
     them when their action no longer waits.
   - Not covered end to end: a plan start card across a restart (unit test only), and the held press (unit test: an
     end-to-end press always lands after the bind).
3. **The actor row.** `Durable`, the `durable` table, `#[derive(Handoff)]` on `Actor`/`Conn`, `Kept` and
   `turn.inflight` replaced, the queue persisted. Written as state changes, so a crashed host's agent can be adopted.
   The shim keeps an agent on a crash ([decision 1](../host-handoff-state.md#decided)). Three pull requests:
   (a) the mechanism with today's behavior, (b) the crash take-over, (c) bot-to-bot requests carried across it.
   **(a) Built** (`host/src/store/durable.rs`, `host/crates/handoff-derive`):
   - The `durable` table and `Durable` trait; `Kept` is the `actor` kind and the turn mark the `turn` kind, each
     version with a stored sample (`host/tests/fixtures/durable/<kind>/v<N>.json`) read back whole by a test (`turn` is
     at version 2, without version 1's `hold.away`).
   - Older hosts' kv rows become version 0 rows as the serving host starts (a range over the kv key, so it costs
     nothing when there are none) and the kv rows go; the upgrade arms read them on the first start after the update.
   - A row that doesn't read is reported (`handoff_restore_failed`) and let go, its agent stopped; a newer host's row
     stays.
   - Every field of `Actor` and `Conn` is classified. Classifying them found four the take-over dropped:
     the user's words for the turn's memory notes, the messages it answers, all the entries it started with, and the
     voice call it answers; the actor row carries them now.
   - The queue: only the user's queued messages needed persisting, and phase 0 did it (queued entries handed to the
     actor at start). The other queued kinds are queued again by their owners (follow-ups, `work::pick_up`,
     `workflows::recover`, team `restart`), so `Actor::queue` is derived.
   **(b) Built**: a crashed host's agent is taken over like a cleanly stopped one's.
   - The shim keeps its agent on any disconnect, not only `Detach`, for 10 minutes ([decision 1](../host-handoff-state.md#decided)); only a
     `Kill` frame stops it. A host's link dropped without letting the agent go sends `Kill` (else a host's own drop
     would leave the agent running 10 minutes).
   - The actor row (`actor` version 4; version 1 upgrades with `running: false`, version 2 with no limit notice held back, version 3 without the session's model) is written as it changes: at the 300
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
   **(c) Built: the turns of a conversation's sides**, all of them since [rounds](../../features/conversations.md#rounds)
   (2.66.0): what each is for, whom it answers and how far it got are in the `rounds` and `questions` tables, so the
   actor row keeps only the page and the hold. A changed hold stops the agent, in either direction, and the turn goes on
   once in its session ([restart](../../features/conversations/restart.md)). Ordinary chats' and threads'
   `Inflight.hold` and `RowLowered` checks stay. Other room turns keep their existing restart behavior.
   In one local exchange at Ask, SQLite triggers counted four inserts or updates of a side actor row across the
   request and reply, including one up to the first prompt and none in the next five quiet seconds. Before (c)
   these turns had no actor row (`Tie::NotResumable`).

## How today's pieces move onto it

Per AGENTS.md, nothing old is kept alongside: each step replaces its predecessor in the same change. An old host's
record is read once through an upgrade arm, then deleted.

| Today | Becomes |
| --- | --- |
| `Kept` written at shutdown into `kv agent.kept.<bot>` | The actor row (`Durable` kind `actor`), written as it changes; `socket` written as the agent starts and `ack` with each state write; the shutdown write adds only the final `ack` as the host detaches. An `agent.kept.*` kv row from an older host becomes a version 0 row as the next host serves (`Store::take_over`), and the upgrade arm reads it unless it lacks the session's modes or cards, which the next host can't stand in for: then the agent is stopped and its turn resumed the old way |
| `turn.inflight.<bot>` string mark | Its own row (`Durable` kind `turn`, `{started, follow_up, hold, own_row, hops}`), not a field of the actor row: entry writes save it in their own transaction (a relayed reply, a turn waiting to go out again), and an agent without a shim (Windows) has a turn but no actor row. `task_source` is read again from the thread's task as the turn is taken over; an older host's mark is version 0 |
| `#[serde(default)]` on new `Kept` fields | `VERSION` + an `upgrade` arm per change |
| `Conn::modes_unread` (a record from before #948) | Gone: the upgrade arm refuses such a record, so its agent is stopped and the turn resumed (`approvals_sync_failed` `unread` went with it) |
| `expire_pending` expiring every card and failing every queued message | Restore step 4–5; `expire_pending` keeps only cards whose asker is gone |
| `Answer::Codync(oneshot)`, `Cmd::Approve`, workflows' `confirm` | Stored actions (`actions::ask`) |
| `idle_tie` → `Tie::Card` for every card | Gone for the agent's own requests (phase 1); for Codync's own once they are stored actions (phase 2) |
| Per-feature kv families (`fallback.*`, `context.*`, `compaction.*`, `cache.*`, `network_*`, …) | Moved kind by kind, each with a round-trip test (phase 4); the ones already behaving (routines, workflows, dev servers) only adopt the versioning |

The shim's own protocol (`crates/agent/src/shim.rs`, `VERSION = 1`) is not part of this. It is a wire protocol
between two processes of the same build, already versioned.
