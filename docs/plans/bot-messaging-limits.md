---
description: Read before you add or change a limit on bots messaging each other, or when you ask what a limit protects against.
---

# Bot messaging limits

> Superseded in part (2.61.0): another bot's `message_bot` request is no longer a task or an exchange notice; it is
> answered in [the two bots' conversation](../features/bot-collaboration.md#how-a-message-runs).
>
> Superseded in part (2.65.0): the opt-in rounds brake is now **Limit conversation rounds** (`conversationRounds`, was
> `botRounds`): one brake on the bot a chain reaches, across every conversation (other computers', threads' too), which
> replaces the network's 8 handoffs (`guard::MAX_HOPS`, deleted) and `threadMessages` (deleted); how often agents talk
> is otherwise prompt guidance ([round limits](../features/conversations.md#round-limits),
> [usage brakes](../features/usage-limits.md#usage-brakes)).

**Status: proposed** (2026-12-04). Stage 1 is **built**; later stages wait for the owner. Decisions waiting for
the owner are listed under [open questions](#open-questions).

**Built since (2026-12-05):** every limit below that bounds the user's own work is now a switch with a number in the
sender's (or the group's) Limits section, off by default ([usage brakes](../features/usage-limits.md#usage-brakes)):
requests per sender (`limits.waitingRequests`, 16 when on), the box (`waitingTasks`, 20), routine runs
(`routineQueue`, 16; a hidden 1000 always holds for public webhooks). The host-wide 64 is gone: only this computer's
bots fill it. The numbers in this page are the defaults the user turns on; the rows below record what was decided.

A user runs a "lead" bot that hands work to other bots on the same computer with `message_bot`. Each request held
one of the lead's 16 slots until its recipient finished the whole job. Long jobs pinned those slots, and the lead was
refused while nothing was actually waiting. The design addresses both slot occupancy and the cost of long message chains.

Sources of truth this builds on. Read them first; this page says only what changes:
[bot collaboration](../features/bot-collaboration.md) (§ How a message runs, § Limits),
[conversation runtime](../architecture/conversation-runtime.md#bots-threads-and-work),
[work: tasks and threads](../features/work.md) (seats, [the usage guard](../features/work.md#the-usage-guard)),
[usage limits](../features/usage-limits.md), [routines](../features/routines.md) (`routines::queue_cap`),
[codync-network](../features/codync-network.md) (per-pair rate limits), [thread lifecycle and
mailbox](thread-lifecycle-and-mailbox.md#routine-runs-and-other-bots-requests), [event box](event-box.md),
[analytics](../features/analytics.md), [analytics events](../reference/analytics-events.md), and the user manual's
[teamwork page](../../web/content/docs/teamwork.mdx) (§ Stopping, limits and restarts).

## Contents

- [Today](#today)
- [What each limit protects against](#what-each-limit-protects-against)
- [Decisions](#decisions)
- [Analytics](#analytics)
- [Stages](#stages)
- [Open questions](#open-questions)

## Today

| Limit | Value | Where | Counts |
| --- | --- | --- | --- |
| Requests per sender | 16 when on (off by default) | `limits.waitingRequests`, `requests::reserve_message_in` | local requests waiting to start |
| Requests host-wide | none (64 until 2026-12-05) | | |
| Handoffs in a chain | no limit (counted) | `requests::Turn::Chat(hops)`, `work::next_hop` | rounds of the sender's reply turns (below); with the brake on, a round without the user pauses past 90% usage (decision 3) |
| To another computer | slot during sending only | `remote::message` | the other computer enforces 8 hops, a burst of 5 per pair, then 1 every 2 min, and refuses duplicates |
| To a coding agent's session | slot released at once | `remote::to_local_session` | a session may never answer |
| Cloud assistant | 16 running per asker | `assistant::MAX_RUNNING` | |
| Recipient's work | `maxThreads` (1–6, default 3, or unlimited) seats; one turn at a time for a bot that answers in its chat | `dispatch::seats_left` | requests wait in the box for a seat, like any task |
| Box | 20 waiting tasks when on (off by default) | `limits.waitingTasks`, `work::tools::place_task` | `add_task` only; requests and routine runs are always added |
| Routine runs | 16 queued per routine when on (off by default); 1000 always | `limits.routineQueue`, `routines::queue_cap`, `HARD_QUEUED` | a running run doesn't count |

**How hops actually count.** A bot that answers a request can't message anyone (`Turn::Request`). A chain goes on only
from the sender's **reply turn**, which starts at the highest hop count of the replies it takes
(`Turn::Chat(reply_hops)`), and each `message_bot` from it adds one. So "hops" counts **rounds of the lead**, not
depth. A lead that sends 10 requests in one turn uses one hop. A lead that works in steps (dispatch, read the
replies, dispatch again) uses one hop per round. Until 2026-12 a chain stopped after **8 rounds** without the user; it now goes on and
pauses only near the usage limit (decision 3). Requests don't
nest through `message_bot`: a bot that needs help says so in its reply, and the lead asks.

## What each limit protects against

| Risk | Right mechanism | Today | After this plan |
| --- | --- | --- | --- |
| **Runaway loop** (bots passing work around forever) | what a loop actually costs: usage | 8 hops | no hop limit; the usage brake (off by default) pauses a chain without the user past 90% (decision 3) |
| **Fan-out burst** (one turn sends hundreds of requests) | a bound on requests **waiting to start**, per sender and host-wide | 16 / 64, but running requests counted too | 16 / 64 on waiting requests only (stage 1) |
| **Concurrent work, processes, memory** | the recipient's own capacity: `maxThreads`, or one chat turn | seats, plus slots pinned by running work | seats only, the same rule as `add_task`, routines and requests from another computer |
| **Recipient queue depth** | the same bound on waiting requests, which all sit in some recipient's queue | 16 / 64 | unchanged |
| **Usage burn** (tokens and plan limits) | the usage reading the host already has (`usage::above`) and the usage guard | nothing on the request path | the usage brake (decision 3) |
| **Host memory per request** | a 32,000-byte message, notices in SQLite | | unchanged |

A slot is a counter. It never measured resources: a running request costs the same whether or not its sender holds
a slot. It belongs on the one thing a counter can bound cheaply, the queue of requests that nobody has started yet.

## Decisions

### 1. A request holds its sender's slot only until it starts (built: stage 1)

`MessageLifetime::start` gives the slot back when the recipient starts the request: a thread of its box takes it
(`sources::begin`). This matches what already happens
for another computer (`remote::message`) and for a coding agent's session. A request that never starts (cancelled,
recipient deleted, host shutting down) gives the slot back when it is dropped, as before. After a host restart a
request that hadn't started is sent again with its slot (`restart`). One that had started fails at once and gives its
slot back.

Why: the 16 slots were meant to bound runaway fan-out, not how long the work runs. A lead with long jobs was refused
while its recipients were busy and nothing was waiting.

**What bounds a lead that dispatches 100 long jobs?** At most 16 of its requests wait to start at any time (64 from
all senders). The rest is refused and the lead is told why. Running work is bounded by each recipient's capacity:
one turn at a time for a bot that answers in its chat, otherwise its `maxThreads` (default 3, at most 6). A lead with
five default workers runs at most 15 jobs at once and has up to 16 more waiting. The lead isn't woken when a request
starts. It is woken when a reply comes back, which is also when the recipient frees a seat and its next waiting
request starts. So "send more once some start" lines up with the turns the lead gets.

**The one case with no ceiling:** a recipient whose `maxThreads` is **unlimited** starts every request at once, so a
single lead turn can start any number of threads on it. Before stage 1 the cap was 16 per sender. This is accepted
on purpose. `add_task` already behaves this way on an unlimited bot (the 20-task box limit counts waiting tasks only,
and they start at once). Unlimited is a ceiling the user chose for that bot, and the recipient bounds the work it
takes on, as for requests from another computer. `bot_request_started` ([analytics](#analytics)) records how many of
the recipient's threads run, so we can see whether this happens. If it does, the fix belongs to unlimited seats
generally (a computer-wide thread ceiling), not to `message_bot` ([Q6](#open-questions)).

A request's task that a sweep puts back to `waiting` after it started (the once-only lost-agent retry) waits without
holding a slot. That case is rare, and it is still bounded by the recipient's seats.

### 2. Refusals say what is full and what to do

The refusal is typed (`requests::Full::{Sender, Host}`) instead of a string. The lead reads:

- sender: "16 of your requests already wait for their recipients to start them: send more once some start (each
  one's reply comes back to you as a turn)"
- host: "64 bot requests already wait to start on this computer: try again once some start"

`message_bot`'s description states the rule up front: at most 16 of your requests wait to start at a time, and one
that runs no longer counts. A request that is admitted is always **queued** (`status: "queued"`), whether its
recipient starts it now or later. The exchange notice shows *Waiting for a reply…* until it starts, then *Running in
X's chat…*. "Queued" and "refused" are the only two answers. A refused request leaves nothing behind, so no notice is
added to the user's chat. The user sees the lead's own account of it.

### 3. No hop limit: a usage brake pauses a chain without the user (built, #617)

*Decided 2026-12-04, replacing "keep 8 rounds".* Watching real chains, a lead and the bots it asks go one answer per
question, and leads that work overnight (each report leading to the next task) stalled at 8 until the user woke up
(#617, a Discord user). The 8 stopped legitimate work and bounded nothing a loop really costs. So:

- **Hops are counted, not capped**: `Turn::Chat(hops)` and the work chain's hops still travel with replies and
  reports (saturating at 255), for analytics (`bot_message_sent.hops`, `chain_paused.hops`). `MAX_REQUEST_HOPS` and
  `work::MAX_HOPS` are gone.
- **The usage brake** (`chat::team::limit::brake`, on `limit::hops`: the larger of the reply and the work chain counts, so a turn has one chain length): a turn the user didn't start (hops ≥ 1) that would
  `message_bot` a bot here, `add_task` or have an ended thread go on (`tell_thread`) pauses when its own agent or the
  recipient's (for work: the agent its threads start on) is past its bot's `pauseNearLimitPercent` (90% unless moved;
  later than the 75% headroom, since a weekly window can sit past 75% for days) of any window of its plan, where that
  bot has **Pause bot-to-bot work near usage limit** on. Built: off by default and adjustable in the bot's Limits
  section, as every brake is ([usage brakes](../features/usage-limits.md#usage-brakes)). The user's own turn (hop 0)
  always goes.
- **Continue** keeps its notice and button (`continueChain`), with new words ("This work paused because its agent
  is near its usage limit…"). It sends "Continue" as the user, so the next round goes; while usage stays past the
  percent the round after pauses again.
- **Known ceiling**: an agent whose plan Codync doesn't read (a custom agent, a stale reading) never brakes, so a
  ping-pong between a lead and a bot it asks on one runs until someone stops it, bounded only by the bot's **Limit waiting requests to bots** when the user turns it on (the host-wide 64 is gone). No loop
  detection: only reply turns hand on (a bot answering a request messages no one, so two coordinators messaging each
  other are two such chains, not a new path), and a lead's round is the work the user asked for.
- **Another computer** kept the network's own 8 handoffs (`codync-network`'s `guard::MAX_HOPS`) until 2.65.0; that
  cap is gone, and the receiving bot's **Limit conversation rounds** (off by default) is the one brake on a chain
  there, checked on its own computer.

### 4. Not a user setting now

No "unlimited" or user-set slot count yet. After stage 1 the reported problem (long jobs pinning slots) is gone with
the default, and the remaining limits bound only work nobody has started. An "unlimited" option would remove the
only guard against a model that loops on `message_bot` within one turn. A setting would also have to ship on iOS,
Android, desktop and the terminal UI together ([cross-platform rule](../../AGENTS.md)). Revisit if
`bot_message_queue_full` shows real users hitting 16 after stage 1 ([Q1](#open-questions)).

### 5. Usage, not counters, is the heavy user's real risk

Codync already reads each agent's plan windows (`usage::above`, per login and model) and has a
per-bot **Slow down near usage limit** guard that holds box work to one thread. Requests in a box are tasks, so a
recipient with the guard on already slows down. What was missing is the **sender's** view: a lead keeps dispatching
while the accounts of the bots it asks run dry. The usage brake (decision 3) now pauses that past 90%; stage 3 still proposes a
softer warning below it ([Q3](#open-questions)):

- `message_bot`'s result for a recipient whose agent is near its limit adds `"usage": "near"` and a note ("b's agent
  is near its usage limit: it may run slowly or stop"). The request is still queued; this is a warning, not a
  refusal.
- `list_bots` shows the same flag, so a lead can pick a bot on another agent or login.
- No usage "budget" per chain: Codync doesn't see per-turn token counts for every agent, and the plan windows are
  shared by every bot on that login. The near-limit flag uses data we already trust.

### 6. Relation to the thread lifecycle and mailbox plan

[Thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md#routine-runs-and-other-bots-requests) keeps a
request as a task in the recipient's box whose report goes back whole as the sender's reply, with no grace period
and no `HostTurn::Mail`. This plan changes nothing there: "started" is the same moment as the task leaving `waiting`
(`sources::begin`). When that plan's mailbox lands, a request still enters as a task, and the slot is still released
at `begin`. If the mailbox later replaces `BotReply` with a mail item, the reply carries `hops` the same way.

## Analytics

Per [adding a feature](../features/analytics.md#adding-a-feature) and [fixing a bug](../features/analytics.md#fixing-a-bug):

| Event | Stage | Properties | Answers |
| --- | --- | --- | --- |
| `bot_message_queue_full` (built) | 1 | `queue`: `sender` \| `host`, `agent` | do users still hit 16 / 64 now that running work doesn't count? The *Bug fixes* insight for the pinned-slot bug |
| `bot_message_sent` (built: `hops`, `agent`) | 2 | `hops`, `agent`; proposed: `fanout` (requests this turn so far), `boxed`, `remote` | real chain lengths now that nothing caps them, and fan-out per turn, to tune 16 |
| `bot_request_started` | 2 | `waitedMs` (queued → start), `running` (the recipient's threads working, with it), `unlimited` | queue waits, how often unlimited recipients run many at once ([Q6](#open-questions)) |
| `chain_paused` (built; was `chain_limit_reached`) | | `via`, `hops` | how often the usage brake pauses real work, and how far in; set against `chain_continued` |
| `bot_message_usage_near` | 3 | `agent` | how often leads dispatch into a nearly spent account |

## Stages

| Stage | Builds | Status |
| --- | --- | --- |
| 1. Slots bound only waiting requests | `MessageLifetime::start` releases the slot; typed `Full` refusal; `message_bot` description; `bot_message_queue_full`; docs and manual | **Built** |
| 2. Measure | `bot_message_sent` (built), `bot_request_started` | in part |
| 3. Usage warning | `usage: near` on `message_bot` and `list_bots` | proposed, [Q3](#open-questions) |
| 4. Tune | defaults from stage 2's data; a setting only if [Q1](#open-questions) says so | after data |

Stage 1 is host-only, with no UI change: the iOS, Android, desktop and terminal clients show the same notices as
before. Stages 2 and 3 are host-only too.

## Open questions

1. **A user setting for the slot limit ("unlimited")?** (a) no setting, measure after stage 1; (b) a per-computer
   setting (16 / 32 / 64), in Settings on every client; (c) per bot, with "unlimited". *Recommended: (a). The
   reported pain was running work, which no longer counts. If `bot_message_queue_full` stays common, (b) without
   "unlimited", since the waiting queue is the only guard against a looping model.*
2. **The hop limit.** *Decided: none; the usage brake instead (decision 3).*
3. **Usage near the limit.** (a) warn the lead (`usage: near` on `message_bot` / `list_bots`); (b) also hold the
   request until the window resets; (c) nothing new, leaving it to the recipient's guard. *Recommended: (a). Holding
   (b) only when the recipient has Slow down near usage limit on, which the box already does.*
4. **Tell the lead when a request starts?** (a) no, the reply is the signal; (b) a quiet line in the lead's next turn
   ("2 of your requests started"). *Recommended: (a). A wake per start would burn the lead's usage for nothing.*
5. **Count requests to another computer against the waiting queue until their computer accepts them?** Today the
   slot covers sending only. *Recommended: leave it. The other computer's rate limits (5 per pair, then 1 every 2
   min) already bound it.*
6. **Recipients with unlimited `maxThreads`.** (a) accept, as decided; (b) a computer-wide thread ceiling for every
   source (`add_task`, routines, requests); (c) count running requests against the sender only when the recipient is
   unlimited. *Recommended: (a), then (b) if `bot_request_started.running` shows runaway counts. (c) would bring back
   the pinned slots for exactly the bots users made unlimited to go fast.*
