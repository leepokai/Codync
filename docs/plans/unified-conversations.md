---
description: Read before you work on what is left of unified conversations, or ask what was decided when talks between bots, threads and groups became one kind.
status: building
updated: 2026-12-31
---

# Unified conversations

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What the tests can't say](#what-the-tests-cant-say)
- [What to watch](#what-to-watch)

## Goal

Every talk between agents is one kind of conversation: bot with bot, thread with thread, a bot with its thread, an
outside party with a bot or a thread, and groups. A group is the same as the others, except that the user takes part.

It was built for 2.66.0. How it works today: [conversations](../features/conversations.md); the rules behind it and
every exception: [why](../features/conversations/why.md). This page keeps what was decided on the way and what is still
open.

## Decided

- 2026-12-22: One kind of conversation, by [five rules](../features/conversations/why.md#five-rules): who talks, where,
  how others are reached, how results come back, what stays behind. Why: before it each kind of talk had a path of its
  own, with four ways to ask or answer a thread and one matter reaching a chat twice.
- 2026-12-22: Only the user speaks to a home (a bot's own chat, a thread's own session); everyone else talks with its
  fork, and a thread's work changes through its task. Why: words that drop into a working thread break its rhythm, pull
  it off its task and stay in its context.
- 2026-12-22: Agents get guidance, not limits; a miss changes the prompt first. Why:
  [guide, don't fence](../architecture/overview.md#guide-agents-dont-fence-them).
- 2026-12-22: Whatever differs is in [one list](../features/conversations/why.md#what-stays-different), each with its
  reason. Why: an exception must rest on security, data isolation, the user's choice or a physical limit.
- 2026-12-22: `update_task` is the one way to change a task, and a change is talked through with the thread's fork
  first. Why: half-thought pieces and their corrections stay in the thread for the rest of its session; the price is
  the forks' turns ([new words for work](../features/work/why-updates.md)).
- 2026-12-22: All of it ships together or not at all, as 2.66.0, with no release cut in between. Why: not recorded.
- 2026-12-22: No compatibility layer; `minApp` rises to 2.66.0 with the release. Why: one set of states replaced the
  request statuses, the question outcomes and the capsule's words
  ([floor history](../reference/compatibility.md#floor-history)).
- 2026-12-22: The capsule stands alone, without the conclusion's text, and never writes Allow, on every client. Why:
  Allow is the normal level; Auto and Ask mean something is held back.
- 2026-12-26: Every client's `minHost` rises in a later release than `minApp` did. Why:
  [the two never rise together](../reference/compatibility.md#changing-what-crosses-the-wire).
- 2026-12-26: Whether models follow the guidance is read from use after the release, in place of the planned 20 runs of
  each check on Claude Code and Codex. Why: real models are called only when the maintainer asks, and the few runs made
  while the texts were written are too few for a rate.

What was decided while each part was built, question by question, with its reason: [rounds](../features/conversations/why-rounds.md),
[records](../features/conversations/why-records.md), [new words for work](../features/work/why-updates.md),
[what comes back](../features/conversations/why-what-comes-back.md), [several recipients and
groups](../features/conversations/why-groups.md).

It replaced these: a conclusion that always woke its home, one conclusion a side once its round was over, a question
from a chat answered in that chat, groups on a path of their own with @-mentions between bots, and the fixed caps on a
group's turns.

## Parts

| Part | State | Pull request |
|---|---|---|
| The plan | built | #1441, #1442, #1446, #1447, #1455 |
| Rounds on every page of two sides, and the upgrade | built | #1467 |
| Records: conclusions at once, the capsule on every client | built | #1628 |
| Threads and their work: `update_task`, talks with a thread's fork | built | #1638 |
| What comes back: reports, questions, late answers, follow-ups, cards, the watchdog | built | #1646 |
| Several recipients and groups | built | #1650 |
| The release: prompts, website, `minApp`, dashboards | built | #1651, #1667 |
| See whether models [follow the guidance](#what-the-tests-cant-say) from 2.66.0's numbers, and tune the prompts where they don't | open | |
| Every client's `minHost` to 2.66.0, and the seam for hosts before it deleted: `old-host.ts`, `OldHostWire.kt`, `OldHostLink.swift`, `capsule` in `tui/net/old_host.rs` | open | |
| Find which agents not yet checked can fork a session in the middle of a turn ([checked so far](../upstream-agents/acp-protocol.md#fork)) | open | |

The `minHost` part waits for a release that doesn't raise `minApp`. An agent that can't fork starts a new session with
the newest messages and the opening words, so the last part changes nothing until it is known.

## Open decisions

None.

## Not doing

- Members of a group on several computers: not part of this plan;
  [groups across computers](../features/groups-across-computers.md) are built on their own.
- Merging two tasks into one: `update_task` on one and `stop` on the other do it, and what the stopped one had half
  done isn't moved. Why: not recorded.
- A hard limit where a model doesn't follow the guidance. Why: agents are guided, not fenced.

## What the tests can't say

The host's tests on stand-in agents cover delivery, restarts, levels and circles. The real Claude Code and Codex on a
scripted model ([`ask-bot` and `hand-over`](../guides/test-stack/upstream-agents.md#claude-code-and-codex)) show in CI
that another bot's answer and a thread's report come home as a conclusion there too.

**Whether a model follows the guidance isn't measured**: that needs real models, which our checks don't call. Each scene
of [`tools/conversation-eval`](../../tools/conversation-eval/README.md) was played once or a few times on each agent
while the texts were written, too few for a rate. What shows it is the use after the release, below.

## What to watch

PostHog's *Conversations* dashboard (id 2559781) shows these, and *Bug fixes* the two that must stay near zero.

| Risk | Seen by | Answer |
|---|---|---|
| All work done and nobody tells the user | Share of `original`, wake rate | The capsule and its dot; then the prompt |
| Changes still drop into a working thread with no talk first, or in pieces | Updates of a working task that follow no talk | The chat's guidance |
| A change is only talked about and never reaches the task | Not seen by a number | The thread's fork says it has to come as the task; then the prompt |
| A thread hears a change twice, or before it was decided | Updates after a talk that already gave the thread a conclusion | The forks' guidance |
| A home gets "under way" and never the answer | Questions `waiting` with nothing running for them: zero (`question_ended` with the reason `lost`) | Built: worked out again at host start and on the watchdog's beat (`rounds::sweep`) |
| A long round's forks know their home only as it was | Age of a round's forks | Rounds end sooner now: work, cards and offline computers hold none |
| More usage | Turns per user message against the numbers above | The prompt |
| Processes and session files per round | [Measured](../features/conversations/usage.md): 350 MB and one file a fork | Built: a round's agents stop when it settles, and their sessions go where the agent can delete one (Codex can, Claude Code can't) |
| The upgrade loosens a level | Built: a test compares every message | Unknown counts as Ask |
