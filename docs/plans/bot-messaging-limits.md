# Bot messaging limits

**Status: proposed** (2026-12-04). Stage 1 is **built**; later stages wait for the owner. Decisions waiting for
the owner are listed under [open questions](#open-questions).

A user runs a "lead" bot that hands work to other bots on the same computer with `message_bot`. Each request held
one of the lead's 16 slots until its recipient finished the whole job. Long jobs pinned those slots, and the lead was
refused while nothing was actually waiting. The user asked for a higher limit, and the owner asked for a full design:
"所以原本佔格子的這個我覺得可以幫我處理一下我覺得要完整 design 一下現在的 message 功能 畢竟還有 hop 限制這些畢竟 user
的用量可能很大幫我思考一下".

Sources of truth this builds on. Read them first; this page says only what changes:
[bot collaboration](../features/bot-collaboration.md) (§ How a message runs, § Limits),
[conversation runtime](../architecture/conversation-runtime.md#bots-threads-and-work),
[work: tasks and threads](../features/work.md) (seats, [the usage guard](../features/work.md#the-usage-guard)),
[usage limits](../features/usage-limits.md), [routines](../features/routines.md) (`MAX_QUEUED`),
[codync-network](../features/codync-network.md) (per-pair rate limits), [thread lifecycle and
mailbox](thread-lifecycle-and-mailbox.md#routine-runs-and-other-bots-requests), [event box](event-box.md),
[analytics](../features/analytics.md), [analytics events](../reference/analytics-events.md), and the user manual's
[teamwork page](../../web/content/docs/teamwork.mdx) (§ Stopping, limits and restarts).

## Today

| Limit | Value | Where | Counts |
| --- | --- | --- | --- |
| Requests per sender | 16 | `requests::MAX_PENDING_MESSAGES_PER_SENDER` | local requests, queued **and running** (before stage 1) |
| Requests host-wide | 64 | `team::MAX_PENDING_MESSAGES` | the same, all senders |
| Handoffs in a chain | 8 | `requests::MAX_REQUEST_HOPS`, `work::MAX_HOPS` | rounds of the sender's reply turns (below) |
| To another computer | slot during sending only | `remote::message` | the other computer enforces 8 hops, a burst of 5 per pair, then 1 every 2 min, and refuses duplicates |
| To a coding agent's session | slot released at once | `remote::to_local_session` | a session may never answer |
| Cloud assistant | 16 running per asker | `assistant::MAX_RUNNING` | |
| Recipient's work | `maxThreads` (1–6, default 3, or unlimited) seats; one turn at a time for a bot that answers in its chat | `dispatch::seats_left` | requests wait in the box for a seat, like any task |
| Box | 20 waiting tasks | `work::MAX_WAITING` | `add_task` only; requests and routine runs are always added |
| Routine runs | 16 queued per routine | `routines::MAX_QUEUED` | a running run doesn't count |

**How hops actually count.** A bot that answers a request can't message anyone (`Turn::Request`). A chain goes on only
from the sender's **reply turn**, which starts at the highest hop count of the replies it takes
(`Turn::Chat(reply_hops)`), and each `message_bot` from it adds one. So "hops" counts **rounds of the lead**, not
depth. A lead that sends 10 requests in one turn uses one hop. A lead that works in steps (dispatch, read the
replies, dispatch again) uses one hop per round and stops after **8 rounds** without the user. "Sub-workers" don't
exist through `message_bot`: a worker that needs help says so in its reply, and the lead asks.

## What each limit protects against

| Risk | Right mechanism | Today | After this plan |
| --- | --- | --- | --- |
| **Runaway loop** (bots passing work around forever) | rounds without the user (hops) | 8 hops | unchanged, plus the measurements to tune it ([Q2](#open-questions)) |
| **Fan-out burst** (one turn sends hundreds of requests) | a bound on requests **waiting to start**, per sender and host-wide | 16 / 64, but running requests counted too | 16 / 64 on waiting requests only (stage 1) |
| **Concurrent work, processes, memory** | the recipient's own capacity: `maxThreads`, or one chat turn | seats, plus slots pinned by running work | seats only, the same rule as `add_task`, routines and requests from another computer |
| **Recipient queue depth** | the same bound on waiting requests, which all sit in some recipient's queue | 16 / 64 | unchanged |
| **Usage burn** (tokens and plan limits) | the usage reading the host already has (`usage::near_limit`) and the usage guard | nothing on the request path | stage 3 ([Q3](#open-questions)) |
| **Host memory per request** | a 32,000-byte message, notices in SQLite | | unchanged |

A slot is a counter. It never measured resources: a running request costs the same whether or not its sender holds
a slot. It belongs on the one thing a counter can bound cheaply, the queue of requests that nobody has started yet.

## Decisions

### 1. A request holds its sender's slot only until it starts (built: stage 1)

`MessageLifetime::start` gives the slot back when the recipient starts the request: either its chat turn takes it
(`queue.rs`, `Queued::BotRequest`) or a thread of its box does (`sources::begin`). This matches what already happens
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

### 3. Hops stay a count of rounds without the user; Continue grants a fresh budget

- **Fan-out and depth are already separate**: fan-out within one turn costs one hop and is bounded by decision 1.
  Depth can only grow through the lead's reply turns, so the hop count measures exactly what a loop does.
- **Replies don't add a hop**: the reply turn inherits the count, and the next `message_bot` adds one. Counting
  replies too would halve the rounds a lead gets for no added safety.
- **Continue** already sends "Continue" as the user's own message, which starts a fresh budget of 8. That stays.
- **Is 8 right?** For a lead that works in rounds, 8 rounds without the user is a reasonable autonomous stretch, and
  fan-out isn't limited by it. Change it from data, not guesses: `chain_limit_reached` already counts the stops, and
  `bot_message_sent` (below) records the hop at each send ([Q2](#open-questions)).

### 4. Not a user setting now

No "unlimited" or user-set slot count yet. After stage 1 the reported problem (long jobs pinning slots) is gone with
the default, and the remaining limits bound only work nobody has started. An "unlimited" option would remove the
only guard against a model that loops on `message_bot` within one turn. A setting would also have to ship on iOS,
Android, desktop and the terminal UI together ([cross-platform rule](../../CLAUDE.md)). Revisit if
`bot_message_queue_full` shows real users hitting 16 after stage 1 ([Q1](#open-questions)).

### 5. Usage, not counters, is the heavy user's real risk

Codync already reads each agent's plan windows (`usage::near_limit`, 75% headroom, per login and model) and has a
per-bot **Slow down near usage limit** guard that holds box work to one thread. Requests in a box are tasks, so a
recipient with the guard on already slows down. What's missing is the **sender's** view: a lead keeps dispatching
while the workers' accounts run dry. Stage 3 proposes ([Q3](#open-questions)):

- `message_bot`'s result for a recipient whose agent is near its limit adds `"usage": "near"` and a note ("b's agent
  is near its usage limit: it may run slowly or stop"). The request is still queued; this is a warning, not a
  refusal.
- `list_bots` shows the same flag, so a lead can pick a worker on another agent or login.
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
| `bot_message_sent` | 2 | `hops`, `fanout` (requests this turn so far), `boxed`, `remote` | real chain lengths and fan-out per turn, to tune 8 and 16 |
| `bot_request_started` | 2 | `waitedMs` (queued → start), `running` (the recipient's threads working, with it), `unlimited` | queue waits, how often unlimited recipients run many at once ([Q6](#open-questions)) |
| `chain_limit_reached` (exists) | | `via` | how often 8 stops real work; set against `chain_continued` |
| `bot_message_usage_near` | 3 | `agent` | how often leads dispatch into a nearly spent account |

## Stages

| Stage | Builds | Status |
| --- | --- | --- |
| 1. Slots bound only waiting requests | `MessageLifetime::start` releases the slot; typed `Full` refusal; `message_bot` description; `bot_message_queue_full`; docs and manual | **Built** |
| 2. Measure | `bot_message_sent`, `bot_request_started` | proposed |
| 3. Usage warning | `usage: near` on `message_bot` and `list_bots` | proposed, [Q3](#open-questions) |
| 4. Tune | defaults from stage 2's data; a setting only if [Q1](#open-questions) says so | after data |

Stage 1 is host-only, with no UI change: the iOS, Android, desktop and terminal clients show the same notices as
before. Stages 2 and 3 are host-only too.

## Open questions

1. **A user setting for the slot limit ("unlimited")?** (a) no setting, measure after stage 1; (b) a per-computer
   setting (16 / 32 / 64), in Settings on every client; (c) per bot, with "unlimited". *Recommended: (a). The
   reported pain was running work, which no longer counts. If `bot_message_queue_full` stays common, (b) without
   "unlimited", since the waiting queue is the only guard against a looping model.*
2. **The hop limit.** (a) keep 8 rounds; (b) raise it to 16 for reply turns only; (c) make it a per-bot setting for
   leads. *Recommended: (a) until `bot_message_sent.hops` and `chain_limit_reached` against `chain_continued` show
   whether users keep pressing Continue. If most stops are continued, (b).*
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
