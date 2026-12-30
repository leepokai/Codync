---
description: Read before you add or change a limit on bots messaging each other, or when you ask what a limit protects against.
status: building
updated: 2026-12-29
---

# Bot messaging limits

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [How it stands](#how-it-stands)
- [What each limit protects against](#what-each-limit-protects-against)
- [Slots](#slots)
- [The usage brake](#the-usage-brake)
- [The usage warning](#the-usage-warning)
- [Analytics](#analytics)

## Goal

A user runs a "lead" bot that hands work to other bots on the same computer. Each request held one of the lead's 16
slots until its recipient finished the whole job, so long jobs pinned the slots and the lead was refused while nothing
was waiting. Chains of messages stopped after 8 rounds until the user woke up. The plan bounds what a limit can bound
cheaply (requests nobody has started) and what a loop really costs (usage), and nothing else.

How it works today: [bot collaboration](../features/bot-collaboration.md#limits) and
[usage brakes](../features/usage-limits.md#usage-brakes).

## Decided

- 2026-12-04: A request holds its sender's slot only until its recipient starts it. Why: the slots were meant to bound
  runaway fan-out, not how long the work runs ([slots](#slots)).
- 2026-12-04: A recipient with unlimited threads may start any number of tasks for one lead. Why: `add_task` already
  behaves this way there, and unlimited is a ceiling the user chose for that bot. If it goes wrong, the fix belongs to
  unlimited threads as a whole, not to messages between bots.
- 2026-12-04: A refusal is typed (`requests::Full`) and says what is full and what to do; "queued" and "refused" are the
  only two answers, and a refused request leaves no notice in the user's chat. Why: the lead can act on it, and the user
  sees the lead's own account.
- 2026-12-04: No hop limit; hops are counted, and a usage brake pauses a chain without the user (#617). It replaced
  "keep 8 rounds" of the same plan. Why: leads that work overnight stalled at 8 until the user woke up; the 8 stopped
  legitimate work and bounded nothing a loop really costs ([the usage brake](#the-usage-brake)).
- 2026-12-04: The brake acts at 90%, later than the 75% of *Slow down near usage limit*. Why: a weekly window can sit
  past 75% for days.
- 2026-12-04: No loop detection. Why: only turns on a reply hand on, so two coordinators messaging each other are two
  such chains, not a new path, and a lead's round is the work the user asked for.
- 2026-12-04: No user setting for the slots (replaced the next day by a switch, below). Why: the reported pain was gone with the default,
  and "unlimited" would remove the only guard against a model that loops within one turn.
- 2026-12-05: Every limit that bounds the user's own work is a switch with a number in the bot's (or the group's) Limits
  section, off by default; the numbers here are where they start when turned on. Why: a brake the user didn't ask for
  reads as Codync being stuck or broken.
- 2026-12-05: The host-wide 64 waiting requests is gone. Why: only this computer's own bots filled it.
- 2026-12-05: 1,000 queued runs per routine always holds, with no switch. Why: public webhooks can fill that queue.
- 2026-12-10: Another bot's request is no task and takes no place in a box; it is answered in the two bots'
  conversation (2.61.0). Why: the user can read it and write there
  ([how a message runs](../features/bot-collaboration.md#how-a-message-runs)).
- 2026-12-20: One brake for every conversation, **Limit conversation rounds** (`conversationRounds`, off by default), on
  the bot a chain reaches, across computers and threads (2.65.0). It replaced the rounds brake `botRounds`, the network's
  fixed 8 handoffs and `threadMessages`. Why: not recorded. How often agents talk is otherwise prompt guidance
  ([round limits](../features/conversations.md#round-limits)).

## Parts

| Part | State | Pull request |
|---|---|---|
| Slots bound only waiting requests, the typed refusal, `bot_message_queue_full` | built | `245aa37279` |
| No hop limit, the usage brake, `bot_message_sent`, `chain_paused` | built | `9a676b6eb0` |
| The brakes off by default and adjustable, in the Limits section on every client | built | `0e0a4dd485`, `474d346bb1` |
| Requests answered in the two bots' conversation | built | #880 |
| One round limit for every conversation | built | #1347 |
| Measure the rest: `bot_request_started`, and `fanout`, `boxed`, `remote` on `bot_message_sent` | open | |
| [The usage warning](#the-usage-warning) on `send_message` and `list_bots` | open | |
| Tune the starting numbers from what was measured | open | |

The three open parts are host-only, with no UI.

## Open decisions

- Tell the lead when a recipient's agent is near its usage limit? Recommended: yes, a warning with the request still
  queued. The others: also hold the request until the window resets (only where the recipient has *Slow down near usage
  limit* on, which its box already does), or nothing new.
- A ceiling on threads for the whole computer, for every source of work? Recommended: no, unless
  `bot_request_started.running` shows runaway counts on bots with unlimited threads.

## Not doing

- Telling the lead when a request starts. The reply is the signal; a wake per start would burn the lead's usage for
  nothing.
- Counting requests to another computer against the waiting queue until that computer accepts them. Its rate limits (5
  per pair, then 1 every 2 minutes) already bound them.
- Counting running requests against the sender when the recipient is unlimited. It would bring back the pinned slots for
  exactly the bots users made unlimited to go fast.
- A usage budget per chain. Codync doesn't see each turn's tokens for every agent, and the plan windows are shared by
  every bot on that login.
- One slot setting per computer (16, 32 or 64). The switch per bot took its place.

## How it stands

| Limit | Value | Where | Counts |
| --- | --- | --- | --- |
| Requests per sender | 16 when on (off by default) | `limits.waitingRequests`, `rounds::ask` | requests to bots here that wait to start |
| Handoffs in a chain | no limit (counted) | `Requests::next_hop`, `work::next_hop` | rounds of the sender's reply turns; with **Limit conversation rounds** on, that many |
| To another computer | slot during sending only | `remote::message` | the receiving bot's **Limit conversation rounds**, when on; the other computer allows a burst of 5 per pair, then 1 every 2 min, refuses duplicates, and puts off what comes past 100 per computer, then 1 every 15 s |
| To a coding agent's session | slot released at once | `remote::to_mailbox` | a session may never answer |
| Cloud assistant | 16 running per asker | `assistant::MAX_RUNNING` | |
| Recipient's work | `maxThreads` (1 to 99, Unlimited by default) | `dispatch::seats_left` | tasks only: a request takes no place |
| Box | 20 waiting tasks when on (off by default) | `limits.waitingTasks`, `work::tools::place_task` | `add_task` only |
| Routine runs | 16 queued per routine when on (off by default); 1,000 always | `limits.routineQueue`, `routines::queue_cap`, `HARD_QUEUED` | a running run doesn't count |

**How hops count.** A chain goes on from a turn on an answer, a report or somebody else's question, which starts at the
highest hop count of what it reads (`Requests::start_turn`), and each message from it adds one. A follow-up's turn goes
on from the turn it was set in, and one the agent begins by itself from the turn before it. So hops count **rounds of
the lead**, not depth: a lead that sends 10 requests in one turn uses one hop, and one that works in steps (send, read
the replies, send again) uses one per round.

## What each limit protects against

| Risk | Right mechanism | Before | With this plan |
| --- | --- | --- | --- |
| **Runaway loop** (bots passing work around forever) | what a loop actually costs: usage | 8 hops | no hop limit; the usage brake pauses a chain without the user past 90%, when on |
| **Fan-out burst** (one turn sends hundreds of requests) | a bound on requests **waiting to start** | 16 per sender, 64 per computer, running ones counted too | 16 per sender, waiting ones only, when on |
| **Concurrent work, processes, memory** | the recipient's own capacity: `maxThreads`, or one chat turn | places, plus slots pinned by running work | places only |
| **Recipient queue depth** | the same bound on waiting requests, which all sit in some recipient's queue | 16 and 64 | 16 per sender, when on |
| **Usage burn** (tokens and plan limits) | the usage reading the host already has (`usage::above`) and the usage guard | nothing on a request | the usage brake |
| **Host memory per request** | a 32,000-byte message, notices in SQLite | | unchanged |

A slot is a counter. It never measured resources: a running request costs the same whether or not its sender holds a
slot. It belongs on the one thing a counter can bound cheaply, the queue of requests that nobody has started yet.

## Slots

The slot is free once the recipient's turn on the request begins, as already happened for another computer and for a
coding agent's session. A request that never starts (cancelled, recipient deleted) gives the slot back as it ends. After
a host restart a request that hadn't started is asked again with its slot, and one that had started goes on without it
([restart](../features/conversations/restart.md)).

**What bounds a lead that sends 100 long jobs?** With **Limit waiting requests to bots** on, at most 16 of its requests
wait to start at any time; the rest is refused and the lead is told why. Each is answered in the two bots' conversation,
one turn after another there, and work a recipient hands out for one is a task, bounded by its `maxThreads`. The lead
isn't woken when a request starts. It is woken when a reply comes back, which is also when the next request in that
conversation starts, so "send more once some start" lines up with the turns the lead gets.

## The usage brake

`limit::brake`, on `limit::hops` (how far into its chain the turn is, or its thread's work when that is further). A turn
the user didn't start (hops of 1 or more) that would message a bot here, add a task or have an ended thread go on pauses
when its own agent or the recipient's is past its bot's `pauseNearLimitPercent` of any window of its plan, where that bot
has **Pause bot-to-bot work near usage limit** on. For work the agent is the one its threads start on. The user's own
turn always goes.

- **Continue** (`continueChain`, a button on the notice) sends "Continue" as the user, so the next round goes; while
  usage stays past the percent, the round after pauses again.
- **Hops travel** with replies and reports (up to 255), for `bot_message_sent.hops` and `chain_paused.hops`.
- **Known ceiling:** an agent whose plan Codync doesn't read (a custom agent, a stale reading) never brakes, so a
  ping-pong between a lead and a bot on one runs until someone stops it, unless the user turned on **Limit waiting
  requests to bots** or **Limit conversation rounds**.

## The usage warning

Not built. Usage, not counters, is a heavy user's real risk: a lead keeps sending while the accounts of the bots it asks
run dry. The brake pauses that past 90%; a softer warning comes before it.

- `send_message`'s result for a recipient whose agent is near its limit adds `"usage": "near"` and a note ("b's agent is
  near its usage limit: it may run slowly or stop"). The request is still queued.
- `list_bots` shows the same flag, so a lead can pick a bot on another agent or login.
- It uses the reading the host already trusts (`usage::above`, per login and model).

## Analytics

| Event | State | Properties | Answers |
| --- | --- | --- | --- |
| `bot_message_queue_full` | built | `queue`, `limit`, `agent` | Do users still hit the limit now that running work doesn't count? The *Bug fixes* insight for the pinned slots |
| `bot_message_sent` | built | `hops`, `agent`; not built: `fanout` (requests this turn so far), `boxed`, `remote` | How long chains are now that nothing caps them, and the fan-out of a turn, to tune 16 |
| `chain_paused` (was `chain_limit_reached`) | built | `via`, `hops` | How often the brake pauses real work, and how far in; set against `chain_continued` |
| `bot_request_started` | open | `waitedMs` (queued to started), `running` (the recipient's threads working, with it), `unlimited` | How long requests wait, and how often unlimited recipients run many at once |
| `bot_message_usage_near` | open | `agent` | How often leads send into a nearly spent account |
