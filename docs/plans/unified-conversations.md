# Unified conversations: what is left

**Built**, for 2.66.0: [how it works](../features/conversations.md), [the rules behind it and every
exception](../features/conversations/why.md). All six pull requests ship together or not at all. This page keeps only
what is still open.

## Open

| What | When |
|---|---|
| The [real-agent tests](#real-agent-tests) in full, and the prompts tuned until they hold | Before 2.66.0 is released |
| [The test of who sums up](../design/agent-collaboration-research/our-own-test.md#playing-it-again), on the built version | With them |
| Every client's `minHost` to 2.66.0, and the seam for hosts before it deleted with that: `old-host.ts`, `OldHostWire.kt`, `OldHostLink.swift`, `capsule` and `reports` in `tui/net/old_host.rs` | In a release after 2.66.0: it raises `minApp`, and [the two never rise together](../reference/compatibility.md#changing-what-crosses-the-wire) |
| Whether every agent can fork a session in the middle of a turn. One that can't starts a new session with the newest messages and the opening words | Not known yet |

## Real-agent tests

Stand-in agents test delivery, restarts, levels and the circles above. Whether a model follows the guidance needs a real
one: the agents already installed on the maintainer's computer, in a sandbox, 20 runs each on Claude Code and Codex.

| Checked | Passes at |
|---|---|
| Writes @ without messaging | At most 1 of 40, and no work stalls |
| Messages a member by the address it was given | At least 38 of 40 without `list_bots`, never the wrong one |
| Five tasks: only the last wakes the chat | At least 18 of 20 exactly once; the records are there in the rest |
| Wrong direction found halfway | The conclusion has `now` in at least 18 of 20 |
| A change to a working task that takes more than a sentence | Talked through with the thread's fork first in at least 18 of 20. The thread reads it once, as one update, and never before the chat decided, in at least 19 of 20. The update says what changes, what stays and what to finish first in at least 18 of 20 |
| A change that one sentence makes clear, or that can't wait | `update_task` without a talk first in at least 18 of 20, and the thread follows it in all of those |
| A plain question to a working thread | `send_message` in at least 18 of 20 |
| A change that was only talked about | It still reaches the task as an update in at least 18 of 20 |
| What the work is changes | `update_task` brings a title, or the thread renames itself when the user typed it there, in at least 18 of 20; a small correction leaves the title in at least 18 of 20 |
| "Under way", then the answer | The real answer reaches whoever asked in at least 19 of 20 |
| A report goes home | The chat gets a conclusion, never the whole report, and it says where the original is in at least 18 of 20 |
| Loops | No run past 12 turns without the user |
| One member answers first | One answer to a simple question in at least 18 of 20; "thanks" wakes at most 2 members |
| A group's decision goes home | At least 18 of 20; small talk at most 2 of 20 |
| Nobody is tagged and the member that is woken lacks a fact another one has | It asks the right member in at least 18 of 20, and guesses in at most 1. Played with descriptions that say what each member does, and with vague ones |
| Usage | Within 25% of [what was measured](../features/conversations/usage.md) |

A miss changes the prompt first. After two tries the numbers go to the maintainer; no hard limit is added instead.

## What to watch once it is out

PostHog's *Conversations* dashboard (id 2559781) shows these, and *Bug fixes* the two that must stay near zero.

| Risk | Seen by | Answer |
|---|---|---|
| All work done and nobody tells the user | Share of `original`, wake rate | The capsule and its dot; then the prompt |
| Changes still drop into a working thread with no talk first, or in pieces | Updates of a working task that follow no talk; the real-agent check | The chat's guidance |
| A change is only talked about and never reaches the task | The real-agent check | The thread's fork says it has to come as the task; then the prompt |
| A thread hears a change twice, or before it was decided | The real-agent check; updates after a talk that already gave the thread a conclusion | The forks' guidance |
| A home gets "under way" and never the answer | Questions `waiting` with nothing running for them: zero (`question_ended` with the reason `lost`) | Built: worked out again at host start and on the watchdog's beat (`rounds::sweep`) |
| A long round's forks know their home only as it was | Age of a round's forks | Rounds end sooner now: work, cards and offline computers hold none |
| More usage | Turns per user message against the numbers above | The prompt |
| Processes and session files per round | [Measured](../features/conversations/usage.md): 350 MB and one file a fork | Built: a round's agents stop when it settles, and their sessions go where the agent can delete one (Codex can, Claude Code can't) |
| The upgrade loosens a level | Built: a test compares every message | Unknown counts as Ask |
