---
description: Read when you ask why plan threads work as they do, such as why only the OS sandbox holds one, why there is no Start button, or why its plan is no file.
status: built
updated: 2026-12-28
---

# Plan threads

**Now:** [plan threads](../features/plan-threads.md), with [what holds one read only](../features/plan-threads/read-only.md) and [the host's side](../features/plan-threads/host.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What the research found](#what-the-research-found)

## Goal

A place to plan work with the bot before anyone does it, apart from the chat and from other threads, that changes nothing, keeps the plan, and turns into work once the user says yes. Reached: `/plan` opens one on the iPhone, Android, the desktop and the terminal.

## Decided

- 2026-12-05: Codync has a plan mode of its own; Claude Code's or Codex's isn't the feature. Why: every agent can then plan the same way.
- 2026-12-05: `/side` stays as it is, one answer as a notice in the chat; a plan thread is a real thread with the thread page. Why: not recorded.
- 2026-12-05: Read only in layers, the agent's own read-only mode and the host gating what it asks to do, failing closed. Replaced on 2026-12-14. Why: not every agent has a read-only mode.
- 2026-12-05: A command outside the read-only list is denied with no card; web fetches are allowed and memory is read only. The denial went with the gate on 2026-12-14: a request is a card now, and the sandbox refuses the write. Why: not recorded.
- 2026-12-05: The plan is no file the agent writes. `save_plan`, which only plan threads may call, keeps it in the host as free Markdown, and the thread page shows the latest one. Why: the agent may write nothing.
- 2026-12-05: The user opens one; the bot can't by itself. The lead bot asks with `open_plan`, and only the user's yes on its card opens it. It replaces the bot opening one with a tool, the first draft of the same day. Why: not recorded.
- 2026-12-05: It opens with the chat's last 24 messages, as `/side` does. The chat isn't interrupted and hears of the plan only when it becomes work. Why: not recorded.
- 2026-12-05: No Start working button, in the ⋯ menu neither. The agent calls `propose_start_work` when it judges the plan ready, and only the user's yes on that card starts work from the saved plan; `/start` typed there does too. Why: the agent can judge when a plan is ready, but must not start work itself.
- 2026-12-05: The working thread is the bot's work: it takes a seat under **Threads at once** and reports to the bot's chat. Why: the bot can follow up on it.
- 2026-12-05: Plan threads take no seat and can be gone back to at any time. They are kept as threads are, 30 days after they last ended, and as long as a working thread started from them exists. Why: not recorded.
- 2026-12-05: At most 3 plan threads of a bot work at once; a further one waits. Why: so a bot can't open many.
- 2026-12-06: They list in their group of the thread list under a small **Plans** label, no longer in a section of their own; since 2026-12-07 above the group's other threads. Why: not recorded.
- 2026-12-07: Browsing works: ego-browser's guide and its scripts run, and the `computer` server only looks. Why: the gate refused every browser command, so planning couldn't open a web page.
- 2026-12-07: The new-thread page has no **Plan first** option any more. Why: a plan thread opens from the bot, by `/plan` or the lead bot's card.
- 2026-12-07: The bot sees a plan thread opened from its chat, talks to it and may stop it; only the user starts work from it. Why: it is that chat's thread as well as the user's.
- 2026-12-07: A plan stays open until work starts from it, and never lists as done before. Why: one whose turn had ended moved to Done though nothing was started.
- 2026-12-14: The OS sandbox alone holds a plan thread. Where it can't, there is no plan mode: no gate, no fallback, and Plan shows as unavailable with why. Why: Codync must not answer an agent's requests for it.
- 2026-12-19: A plan thread is a fork of the bot's chat, lists the chat's tools and is refused those that aren't its own. Why: a session's tools and history must stay as the chat's for the prompt cache ([append-only](../architecture/prompt-format.md#append-only)).

## Parts

| Part | State | Pull request |
|---|---|---|
| Host: opening, `save_plan`, the start card, the working thread | built | `fb7ce76f5c` |
| Terminal | built | `0d6628569f` |
| Desktop | built | `f7305e1d78` |
| iPhone | built | `795ad3d84f` |
| Android | built | `6f90ce5849` |
| The bot sees its plan threads and talks to them | built | `d5ff3bb020` |
| Held by the OS sandbox: macOS and Linux, Windows, and nowhere else | built | #1004, `189558d712`, #1026 |
| The start card outlives a host restart | built | #1259 |

## Open decisions

None.

## Not doing

- Holding an agent read only without the sandbox (its own plan mode, a command classifier, a copy as a stand-in): built first, and taken out on 2026-12-14.
- Plan threads in a group, or without a bot: a plan needs one bot's tools and its chat.
- Work that starts from a word in a message: only the card's yes and `/start` start it.

## What the research found

What exists and is reused (file refs are the starting points, not the whole change):

| Need | Already there | Gap |
| --- | --- | --- |
| A thread with its own session that the user talks to | A thread the user starts (`startThread`, `Source::User`, `sources::add_thread`): takes no seat, its result stays in the thread, notifies with a dot | A kind of task that says "plan" |
| A special thread kind with its own page beside a document | The workflow thread (`Setup::workflow`, desktop `WorkflowChat.tsx`) | Its document is a canvas, not text; copy the pattern, not the code |
| Snapshot of the chat | `chat::side::snapshot` (24 messages, each cut at 2,000 chars) | Move it to a shared helper |
| Host-parsed command at save time | `/side` in `chat::messages::save` and `hand_on`; `BUILT_IN` in `agent/bot/commands.rs` | `/plan` beside it |
| A turn held below the bot's mode, and a tool allowlist that fails closed | `Ceilings` (`chat/team/ceilings.rs`, `UNDER_CEILING`), `Modes::under` (`crates/agent/src/modes.rs`), `sync_mode_under` (`agent/bot/modes.rs`) | A read-only level: `Modes::under` knows `Ask` and `Auto`, while `rank` already puts `readonly` and `plan` at 0 |
| Which tools a thread's `chat` server lists | `ChatOf::{Bot, Thread, Room}` and `work::thread_may` (`mcp.rs`, `chat/work/tools.rs`) | `ChatOf::Plan` |
| Choice cards | `request_decision`, `respondDecision`, `work::card_actor` | A thread's card today goes to the bot's chat (`work::mark`); a plan thread's must stay in the plan thread |
| Permission requests | `Actor::on_permission` (`agent/bot/updates.rs`), `request.rs` (kind, title, `rawInput.command`, locations, options) | No gating by kind, no command classifier; the only deny is `cancelled` |
| Agent-level config at session start | Claude's session `_meta.settings` (`launch.rs::claude_options`), Codex's `CODEX_CONFIG` (`codex_config`) | Plan-thread settings |
| Latest-version document | Artifacts (`chat/artifacts.rs`); ACP `plan` entries (the agent's todo list, `EntryKind::Plan`, one of the turn's steps) | The todo list is not the plan: it is the agent's own steps, rewritten every turn |

Two traps the research turned up:

- **The host doesn't hold a mode once set.** `sync_mode` sets it once per session; an agent that leaves it (Claude
  leaves Plan when ExitPlanMode is approved) stays out until the next session. Only a ceiling re-checks, and only
  before each turn.
- **`plan` is already a wire name.** `work[].plan` is the usage ring (`PlanRing`, `plan_ring.rs`: the account's
  subscription plan). Everything here uses `planDoc` / `planThread` on the wire to avoid the clash.
