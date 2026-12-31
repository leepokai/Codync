---
description: Read when you ask what a host restart lost before 2026-12-12, which of it is still lost, or what turn_kept and approvals_sync_failed counted then.
---
# What a host restart lost

Read from the code and from PostHog on 2026-12-12, with what was fixed since noted in the table. What is still lost is phase 4 of [the plan](../host-handoff-state.md#what-is-left).

## Contents

- [Why](#why)
- [What was lost on a restart](#what-was-lost-on-a-restart)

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

## What was lost on a restart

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
| Mail for a peer that is away (codync-network outbox, 24 h letters), dedupe of letters taken | all in `crates/network` `Node` memory; bots' questions and answers go again since 2.66.0 | code |
| Remote-request waits, cloud-assistant replies, request budgets | `chat/team/remote.rs`, `assistant/replies.rs`, `requests.rs` memory | code |
| Memory write credit for the turn (`chat/memory/turns.rs`: "a host restart forgets turns") | memory | code |
| Per-session context usage, `reports_compaction`, `codex_home`, sessions other than the kept one | not in `Kept` | code |
| A sign-in in progress (PKCE verifier, device-flow polling) | `market/oauth.rs` `PENDING` | code |

PostHog, last 30 days of `turn_kept`: 1,124 idle agents left and 912 adopted; 419 mid-turn left and 311 adopted.
Failures were `shim_gone` 143 (mid-turn), `no_task` 87, `unclaimed` 70, `no_session` 37, `not_resumable` 23,
`restart` 23, `cancel` 12, `detach` 10, `agent_changed` 10, `unreadable` 8. Separately, `approvals_sync_failed` stage
`stale` fired 3,865 times. That stage means "at host start a thread's mode didn't match its bot's" (`align_threads`).
It is a copy of a value kept in two rows and reconciled at start, which is the drift this plan's
[derive, don't copy](../../architecture/agent-shim/handoff-state.md#the-three-classes) rule avoids. Looked into in phase 0: it fires once per thread found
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
