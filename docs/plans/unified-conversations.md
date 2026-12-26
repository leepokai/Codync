# Unified conversations: what is left

**Built**, for 2.66.0: [how it works](../features/conversations.md), [the rules behind it and every
exception](../features/conversations/why.md). All six pull requests ship together or not at all. This page keeps only
what is still open.

## Open

| What | When |
|---|---|
| Whether models [follow the guidance](#what-the-tests-cant-say), and the prompts tuned where they don't | Once 2.66.0 is out, from its numbers |
| Every client's `minHost` to 2.66.0, and the seam for hosts before it deleted with that: `old-host.ts`, `OldHostWire.kt`, `OldHostLink.swift`, `capsule`, `came_home` and `reports` in `tui/net/old_host.rs` | In a release after 2.66.0: it raises `minApp`, and [the two never rise together](../reference/compatibility.md#changing-what-crosses-the-wire) |
| Whether every agent can fork a session in the middle of a turn. One that can't starts a new session with the newest messages and the opening words | Not known yet |

## What the tests can't say

The host's tests on stand-in agents cover delivery, restarts, levels and circles. The real Claude Code and Codex on a
scripted model ([`ask-bot` and `hand-over`](../guides/test-stack/upstream-agents.md#claude-code-and-codex)) show in CI
that another bot's answer and a thread's report come home as a conclusion there too.

**Whether a model follows the guidance isn't measured**: that needs real models, which our checks don't call. Each scene
of [`tools/conversation-eval`](../../tools/conversation-eval/README.md) was played once or a few times on each agent
while the texts were written, too few for a rate. What shows it is the use after the release, below.

## What to watch once it is out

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
