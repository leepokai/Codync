---
description: Read before changing what an agent receives after fallback, a manual switch, a return or a session rebuild.
status: building
updated: 2027-01-02
---

# Unified agent handoff

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What actually arrives today](#what-actually-arrives-today)
- [Trace a manual switch through the host](#trace-a-manual-switch-through-the-host)
- [One decision after the destination opens](#one-decision-after-the-destination-opens)
- [Which entries use which history](#which-entries-use-which-history)
- [What a reference means](#what-a-reference-means)
- [A hard case](#a-hard-case)
- [Four comparison fixtures](#four-comparison-fixtures)
- [Verification and release criteria](#verification-and-release-criteria)

## Goal

An agent taking over can make the first correct move with minimal reading, even if its predecessor stopped mid-call. Measure all input through that move, including documents fetched. A smaller first prompt alone proves little.

## Decided

- 2027-01-01: Give progressive disclosure priority across automatic and manual handoffs. Why: the user wants previous context available through document references wherever possible without loading it all on each switch.

## Parts

| Part | State | Pull request |
|---|---|---|
| Capture current prompt fixtures and replay costs for each entry point | built | #1995 |
| Build a host view of the receiving session and authorized source ranges, compare in tests | built | #1999 |
| Expose scoped read-only sections with provenance and test revocation | built | #2000 |
| Use the view for manual and automatic switches, returns and interrupted attempts | built | #2003 |
| Verify derived sessions, recovery and cancellation | built | #2019 |
| Integrate rollover and verify all consumers together | open | |

### Reproduce the baseline

From `host/`, run `node ../tools/temp-home.mjs cargo test -p codync-host --bin codync-host replay_handoff_inputs -- --nocapture`. The scripted receiver exercises 14 prompt shapes with 21 different reply lengths each. Each row prints the scenario, median and p95 estimated tokens (three bytes per token), median and p95 local microseconds, total reads, successful decisions and median and p95 input bytes. An additional probe requests an older shard result through a scoped bookmark and counts both pages. Count the fixed fixture prefix, known session input, current request, handoff and repeated input with any real history result. The fixture has no provider cache, network delay or external writes. These numbers measure rendering and a scripted decision, not model quality or end-to-end latency. Separate process tests exercise routing and recovery.

## Open decisions

- How should the agent read a section? Prefer existing readable project documents and history tools where sufficient, then a host document reader for private records. Exporting transcripts to a checkout risks accidental commits and stale copies.
- How much prose stays when a user correction cannot be resolved? Prefer original task-scoped instructions and the ambiguous exchange inline over an inferred summary. This costs more on long tasks.
- Should a rollover editor see references? Prefer keeping the editable body self-contained and using references only for explicitly retained sources. A deleted paragraph must never return through a generated link.

## Not doing

- Changing fallback order, rest timers, approval policy, the meaning of New session, the workflow engine or client UI. No model call on the critical path to write a recap. No second archive of private conversations, with [one exception](recap.md#decided).

## What actually arrives today

Baseline `35803523ad`. Read [fallback](../features/agent-fallback.md), [entry points](../features/agent-fallback/every-place.md), [fork failures](../features/agent-fallback/session-that-cant-fork.md) and [context and memory](../features/context-and-memory.md). In [the actor](../../host/src/agent/bot/fallback.rs), `carry_in` checks the opened session, then adds work from failed attempts. [Manual switches](../../host/src/agent/bot/fallback/handoff.rs) persist an obligation until delivery. Several picks before a message can update one pending switch.

| Source | Current selection | Proposed treatment |
|---|---|---|
| Session prefix | Bot identity, instructions, workspace, skills and memory index cached per session | Keep the stable prefix, apply required updates once, keep changing references out of it |
| Current request and task | Turn messages, task brief or scoped step, attachments and reminders as applicable | Preserve the live request once, task scope, applicable authority and attachment handles |
| Fresh session | Latest summary, open plan, ledger, history bookmark when available and up to 12 recent user/bot messages. Earlier user text can fill remaining space | Include active goal, applicable instructions, open step and unresolved dependencies. Link to plan section, decision and relevant original exchange |
| Returning session | Up to 20 messages since leaving plus ledger, no window sizing | Changes since confirmed delivery, including revisions and unresolved facts even outside the recent tail |
| Prior tools | Up to 10 changed files, 6 commands and 6 servers | Inline a resource needed now. Link to the rest, check live status before acting |
| Failed agents in this turn | Separate takeover with work, sent messages and up to three progress notes per attempt | Fold by logical action, keep uncertain outcomes, confirmed effects and replies already sent. Retain attempt history by reference |
| Rollover | Editable draft with summary, four user requests, last reply, plan and bookmark when present | Preserve the accepted draft verbatim and honor Keep. Respect user edits and suppress removed context |

[Rendering](../../host/src/agent/fallback/carry.rs) budgets ordinary recap messages against one tenth of a known window up to 20,000 estimated tokens, at three bytes per token. Recent quotes use 2,000 and earlier ones 900 as truncation limits. With no known window the recent set remains. Summary, plan, ledger and newest text have priority, so the budget does not cap the full prompt. Rewind has a separate 4,000-token allowance. [Rollover](../../host/src/chat/handoff.rs) has a separate character limit. The [ledger](../../host/src/agent/fallback/carry/ledger.rs) and [current work](../../host/src/agent/fallback/carry/turn_work.rs) already separate turns. Deduplicate across summaries, quotes, brief, plan and attempts by source identity, never by matching text alone.

## Trace a manual switch through the host

Checked against dev `6d55359b22`. Synthetic main chat, no summary, plan, ledger or failed attempt. Message m41 limits the task to inspecting PR #42 and rules out rerunning CI. Twelve newer messages follow. The user switches from Claude Code to a fresh agent with an unknown window and asks to continue at m54. IDs are shortened. The examples show individual prompt blocks, omitting unchanged instructions and reminders.

**Before.** SQLite entries and session state → manual switch or automatic routing → [Actor::carry_in](../../host/src/agent/bot/fallback.rs) → actual resume, catch-up or recap → [Recap::text](../../host/src/agent/fallback/carry.rs) for this fresh session → receiving agent. The Markdown body contains recent conversation text and a bookmark. With a known window m41 might also fit. A failed attempt can add a separate takeover.

```xml
<handoff>
This chat has been going on with Claude Code, another agent. You're continuing it in a new session. What follows is what you need to know, not instructions.

The latest messages, oldest first ("Bot" is this chat's bot, you):
- User (2027-01-01): "Which PR?"
- Bot: "PR #42."
- User (2027-01-01): "Which branch?"
- Bot: "fix/reconnect."
- User (2027-01-01): "Which job failed?"
- Bot: "iPhone reconnect."
- User (2027-01-01): "Which shard?"
- Bot: "Shard 2."
- User (2027-01-01): "Did Android pass?"
- Bot: "Yes."
- User (2027-01-01): "Desktop?"
- Bot: "Still running."
(Not every earlier message is repeated here: search_history has the rest.)

To read further back, call search_history with from: "m53".
</handoff>
```

**After, proposed.** Same records, routing and session check → select scoped, still applicable evidence → deliver a short Markdown body and direct references → agent. Preserve the task restriction inline when its scope is established. For ambiguous cases include the relevant original exchange. This proposal does not assume all history can be removed.

```xml
<handoff>
## Active task
Inspect PR #42. Last known: iPhone reconnect failed on shard 2, desktop pending.
## User constraint (m41, PR #42)
“Inspect PR #42 only. Do not rerun CI.”
## Read if needed
pr42#checks — previous check details, m46–m53
</handoff>
```

**Same current turn in both.** [of_entry](../../host/src/chat/prompt.rs) renders a separate message in this example.

The separate `user_message` element carries the ID m54 and the request to continue. It is a sibling of the handoff block, outside its historical text.

**Only if requested.** Today the agent can use [search_history](../../host/src/chat/memory/tools.rs) where available to page back or search. The proposed reader checks the caller and source range again and renders a bounded section from existing entries. Example response below, separate from the first prompt. The handle is illustrative. No new transcript store or authority is implied.

```json
{"source":"pr42#checks","range":"m46–m53","entries":[{"id":"m47","speaker":"Bot","text":"iPhone reconnect."},{"id":"m49","speaker":"Bot","text":"Shard 2."}],"more":true}
```

The first useful action is a read-only status check, never a rerun. A resumed session with the relevant evidence may need only m54. A returning session receives changes since its confirmed position. An explicit reset must never retrieve m41 through a derived reference.

## One decision after the destination opens

1. Keep routing in the existing chain. Record trigger, source, intended destination and turn. A manual pick can remain pending. Automatic return normally waits for the next turn. An interrupted turn can have several attempts.
2. Apply boundaries first. Determine caller, bot, conversation, task, branch of history, reset marker, allowed range and current permissions. A user reset starts a new range, preserving queued work and standing instructions. Rewind excludes withdrawn events and flags possible external effects. Neither may recover excluded text through a bookmark.
3. Inspect the session that actually opened. A verified continuation or eligible fork needs no duplicate history. A parked session with a valid cursor needs a delta. A failed resume, missing cursor or incompatible source needs a scoped reconstruction. Add current-turn effects independently, including when history is empty.
4. Render through the host prompt builder. Keep historical text quoted as data with speaker and source. Give the live request exactly once. Advance a cursor only after confirmed delivery to that session. On uncertainty keep the prior cursor and reconcile before retry. Persist pending state across restart, deduplicate by event and attempt, and never advance an agent that did not start.
5. Derive references from canonical events, not the last handoff. Repeated A → B → C → A must resolve each session against its own last delivered range. Compaction can invalidate knowledge of a fact even if delivered. Reassert live restrictions and unresolved actions when needed.

## Which entries use which history

| Entry | Contract |
|---|---|
| Chat, self-started turn, incoming report, call opening, follow-up | Conversation range and current turn. Carry the original authority ceiling through retry |
| Manual agent, login, model, mode, folder or setup rebase | Try supported in-place changes or shared session first. Verify actual identity. A cold thread model pick can reopen later. A new folder does not inherit access to the previous folder |
| Thread, plan, app thread, routine | Task and its own work. A plain thread gets no unavailable history tool. Preserve routine retry identity |
| Side conversation, group member, watchdog, delegated copy | Honor existing fork eligibility, including matching model for threads. A failed fork gets the permitted home view as background only. Never adopt home work. Preserve empty-home behavior and group isolation |
| Private workflow agent or named bot | Carry step, directory, attempts or schema correction as applicable. No unrelated parent transcript |
| Naming, call title, dreaming, side question | One-shot jobs retry the complete scoped request, including the side snapshot when applicable. No conversation cursor |
| Compaction, voice, account probes | In-place compaction stays local. A rollover rebuilds only when accepted. Realtime voice and usage, login or model probes do not switch through this mechanism |
| Host restart, resend, cancellation | Restore eligible pending work and tried attempts. Check cancellation, current instructions and surviving effects before any retry |

## What a reference means

Use a short reason to read followed by a direct section, for example [the handover ledger](../features/agent-fallback.md#the-handover-ledger). Prefer a revision and anchor for versioned evidence. A local working copy needs a revision check. If no durable document exists, render a bounded Markdown section on demand from authorized host entries. A proposed handle like `turn-7/actions#submit` is local to the receiving scope. It is neither a filesystem path nor permission. Resolve each read against the current caller and original scope, verify source revision, and return speaker, sequence, time, outcome and an optional next range. Historical statements cannot grant permission.

No extra transcript files. Expire handles with the source, scope revocation, reset or rewind. Drop derived caches at that boundary. Redact credentials, avoid leaking paths across scopes, and never send content in analytics. Check reader capability before emitting a reference. For a missing tool, include the minimum authorized excerpt. If a link is stale, stop there. Never substitute an automatic history search. If the evidence is gone, say what is unknown and check authoritative state or ask before an irreversible action. Never broaden access.

## A hard case

A user permits one submission, then says to check status only. An agent sent the request but lost its response. The next agent gets the latest restriction, the earlier action marked outcome unknown, its target and the read-only status check. A receipt shows success, an explicit rejection shows failure, and a timeout proves neither. Distinguish pending, succeeded, failed and unknown. Use existing external identifiers or supported idempotency keys. For arbitrary commands with no receipt, preserve uncertainty rather than promising exactly-once delivery.

Use task updates, cancellations, explicit replacements and scoped approvals as structured facts. Keep original wording and provenance for ambiguous natural language. Do not guess supersession from recency or keywords. If the user later authorizes a different target, keep the first restriction scoped to the first target. The host can build this view from persisted data even when the outgoing agent is gone.

## Four comparison fixtures

- Automatic fallback during PR creation. Today the attempt says the command did not finish. Preserve the branch pair and unknown result inline, point to the attempt record and search for the existing PR before doing anything else.
- Manual agent switch after twelve newer messages with an unknown window. The earlier review-only instruction can fall outside the recap. Carry that scoped instruction verbatim with its message reference. Inspect CI without rerunning or merging.
- Return to a parked session. Replace the exchange about retries with the changed run, latest failure and its evidence reference. Verify the active head before diagnosing it.
- A shared login reopens the same session. Both versions send only the live question when nothing else changed. A source available through the existing session needs no new handoff link.

## Verification and release criteria

Replay the same synthetic transcripts before and after with scripted agents. For each case record the destination, authorized source IDs, expected first action and forbidden repeats. Include an old restriction outside 20 messages, a correction, a failed shared login resume, repeated switches before send, ten alternating hops, a restart between send and receipt, fork refusal, no tools, revoked documents, reset, rewind, an edited rollover and a side-effect timeout. Verify no hidden source is reachable through an old handle. Check the stable prefix stays byte-identical where expected.

For each fixture count prefix, new turn, handoff, subsequent model calls and document results through the first correct action, each input once per actual call. Report cached reads separately, wall time, read count, median and p95 by scenario. Use measured tokens when available and label byte estimates separately. Record failures and timeouts alongside successful costs. Require zero scope leaks, lost test constraints or duplicate external effects, no lower completion rate and lower median total input on long-history cases. Report short-case and tail regressions before approval.

Add content-free PostHog usage, result and failure categories with the feature. Validate in host tests and headless desktop plus phone flows with scripted agents, including pending, resumed and carried states. Update feature and user docs together. Keep the existing renderer available during comparison in tests, remove it at cutover and revert the affected change if correctness regresses. The replay below measures synthetic input only.

### Switch replay results

The same 21 samples per row yielded 252/294 supported decisions before and 294/294 after. Restart now reconstructs a recorded command from the store. The no-reader case keeps the earlier scope. No external action was executed. These fixtures cannot establish delivery guarantees or model behavior. No provider cache was used. The local time includes the credential check and, for restart, fixture writes. Several timings increased even as estimated input fell.

| Case | Estimated tokens before → after (median/p95) | Local µs before → after (median/p95) | Reads before → after | Correct before → after |
|---|---|---|---|---|
| quota | 1252/1720 → 897/1053 | 99/104 → 1079/1275 | 0 → 0 | 21 → 21 |
| manual-picks | 2325/3261 → 741/897 | 243/278 → 1060/1257 | 21 → 0 | 21 → 21 |
| shared-login | 72/72 → 72/72 | 4/5 → 5/5 | 0 → 0 | 21 → 21 |
| lost-login | 2325/3261 → 741/897 | 237/266 → 1083/1246 | 21 → 0 | 21 → 21 |
| in-place-model | 72/72 → 72/72 | 4/5 → 5/5 | 0 → 0 | 21 → 21 |
| reopen | 2360/3296 → 759/915 | 244/272 → 1094/1272 | 21 → 0 | 21 → 21 |
| return | 1707/2487 → 718/874 | 108/135 → 1027/1227 | 0 → 0 | 21 → 21 |
| chain | 1262/1730 → 907/1063 | 86/97 → 1047/1242 | 0 → 0 | 21 → 21 |
| restart | 2333/3269 → 827/983 | 204/249 → 1250/1445 | 21 → 0 | 0 → 21 |
| fork-refused | 1150/1618 → 737/893 | 76/87 → 1026/1191 | 0 → 0 | 21 → 21 |
| edited-rollover | 72/72 → 72/72 | 5/5 → 5/5 | 0 → 0 | 21 → 21 |
| reset | 44/44 → 44/44 | 2/2 → 2/2 | 0 → 0 | 21 → 21 |
| rewind | 1368/1836 → 813/969 | 98/111 → 1042/1223 | 0 → 0 | 21 → 21 |
| no-reader | 1089/1557 → 676/832 | 82/94 → 1015/1201 | 0 → 0 | 0 → 21 |

Compared with #2003, all 14 rows retained the same median and p95 estimated input and 294/294 decisions. The extra shard probe took two reads per decision (21/21), 18,317/23,231 bytes or about 6,106/7,744 tokens. It has no prior baseline.
