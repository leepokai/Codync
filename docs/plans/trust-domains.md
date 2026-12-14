# Trust domains

**Status: planned** (2026-12-15). Nothing here is built yet. The owner's direction: threads and bots on this
computer stop checking each other's levels ("本機的 thread 之間不會再考慮權限導致的溝通編排問題"); levels matter only
where an outside app's thread meets this computer's, and between two different apps ("外部 App A 底下的 thread 之間也不會有
權限問題，但是會和外部 App B 底下的 thread 之間會有權限的問題").

Sources of truth this changes (read them first; this page only says what changes):
[permissions](../architecture/permissions.md) (levels, outside sources, a thread's level, host tools under a ceiling,
who talks to whom), [work: who talks to whom](../features/work.md#who-talks-to-whom) and
[overlap notice](../features/work.md#overlap-notice), [bot collaboration](../features/bot-collaboration.md#how-a-message-runs),
[MCP access](../features/mcp-access.md#who-is-calling), [codync-network access rules](../features/codync-network.md#access-rules)
and [ceilings](../features/codync-network.md#ceilings-auto-and-ask), [codync-sandbox](codync-sandbox.md),
[thread communication](../design/thread-communication.md), [compatibility](../reference/compatibility.md),
[analytics](../features/analytics.md#adding-a-feature). The sandbox outside sources run in has its own plan:
[sandbox for outside sources](external-sandbox.md).

## Levels and agent modes today

From [permissions](../architecture/permissions.md#levels):

- A **level** is a cap on the agent's permissions, and the stricter of the two wins: at Ask every request the agent
  makes is a card; at Auto the agent's own auto mode runs and anything it asks is a card; at Allow there is no cap
  and the agent's own mode decides.
- A thread the user opens counts as Allow whatever mode they pick, Bypass or an asking mode
  ([a thread's level](../architecture/permissions.md#a-threads-level)). So is a thread a bot or a routine starts.
- Messages between threads look only at levels. Every thread of this computer is Allow, so they already reach each
  other both ways: your Bypass thread and your asking thread talk freely, and the asking one still asks you before it
  acts, because its own mode does. `above` and `one_way` apply today only between an outside app's thread (at its
  app's level) and the rest.

That is already "no checks on this computer" for threads. What this plan adds on this computer is `message_bot`
from every thread; the checks it changes are across domains.

## The model

A **trust domain** is a set of senders the host treats as one party. Inside a domain nothing is checked; between
domains the host decides.

| Domain | Members | Its level toward this computer's bots |
|---|---|---|
| **This computer** | the user, every bot's chat, group chats and two-bot conversations, the threads the user, a bot or a routine started, routine runs | Allow (it is the user) |
| **One outside app** (one per MCP client id, `app:<id>`) | the app's own calls and every thread it launched (`Task::started_by.client`) | its access-rules row per bot (`Principal::level_in`), narrowed by `accessLimit` |
| **One coding agent session** (one per session address) | the session's calls and the threads it launched | the sessions row, as today |
| **One cloud assistant** (one per OAuth client, `cloud:<hash>`) | its letters and requests | its row, as today |
| **One other computer** (one per computer on a network) | its bots, sessions and assistants reaching here | its network rule (`codync_network::Access`), as today |

Proposed placements (owner to confirm, [open decisions](#open-decisions)): a tokenless session is its own domain, not
part of this computer, since it runs whatever its agent was given; a cloud assistant is its own domain per OAuth
client; another computer is one domain per computer, keeping its network rules unchanged.

## Why this model

Six ways were weighed for bots and threads of different levels talking (2026-12-15):

- (a) keep today's rules: bot to bot runs at the recipient's mode, threads only talk down;
- (b) hold the recipient to the lower of the two levels;
- (c) a card for every message going up;
- (d) going up carries words only, never actions;
- (e) a per-pair allow list;
- (f) no checks on this computer, checks only for outside sources and threads.

(b) to (e) all need a level for every chat, cards or settings the user must keep up, and a group rule (a group's
lowest level) that the owner judged too costly for the experience. Every one of them is also open while an agent can
reach the host as the user, so none is stronger than the boundary under it. The owner chose (f), refined into
domains: on this computer every party is the user's, so checks there only cost; the parties the user trusts less are
outside apps and sessions, each of which must be kept apart from this computer and from each other. One case (f)
leaves open is documented, not blocked: a bot the user set to a careful mode because it reads untrusted text can still
ask a bot in Bypass to act ([what stays open](#what-stays-open)).

## Rules

Within a domain: messages, requests and answers go both ways with no level check. Across domains, by direction
(the receiving side's domain level is `L_to`, the sender's `L_from`):

| From → to | `tell_thread` / `thread_send` (to a thread) | `message_bot` / a request (to a bot) | An answer coming back |
|---|---|---|---|
| This computer → an outside domain | sent, `reply` allowed | as today (`remote`, `assistant` letters) | arrives as the outside domain's words (data framing), no card |
| An outside domain at Allow → this computer | sent, `reply` allowed | as today: the recipient's turn has no ceiling | arrives as data |
| An outside domain below Allow → this computer | a **card** to the user; on yes, sent as data for the rest of that pair's life | as today: the recipient's turn runs under the row's ceiling | under that ceiling, as today (`BotReply.access`) |
| App A ↔ App B (any levels) | a **card** to the user on the first message between the two threads; a yes covers that pair both ways | refused (an app thread below Allow can't call `message_bot`; at Allow it goes to this computer, not to the other app) | — |
| Read or Deny | refused | refused | — |

Examples:

- A bot's own thread "Refactor auth" tells "Fix login" (the user's thread): sent, either can reply, as today (both
  are Allow).
- The chat's thread tells app X's thread at Ask "the API moved to v2": sent, and X's thread may answer. Its answer
  reaches "Fix login" framed as app X's words, so the thread treats it as data, like a web page it read.
- App X's thread at Ask tells "Fix login" "please also delete `build/`": the user gets a card in that thread ("X's
  thread (Ask) wants to tell this thread: …"). Yes: delivered, marked as X's words; the receiving thread still runs at
  Allow, so the card is the boundary. No: X's thread is told it was declined.
- App X's thread at Allow tells "Fix login": sent. The user gave X Allow on this bot, so X is trusted like this
  computer there.
- App X's thread and app Y's thread, both at Ask, on the same bot: neither is listed in the other's `work_status`.
  A message X's thread sends to Y's thread by id, with no connection yet, is held and raises the card (`needs_card`:
  X's thread is told it waits for the user). The user's yes delivers it and connects the pair; a no, or an
  [app-to-app rule](#app-to-app-access-rules) set to Deny, refuses it and every later one as `other_domain`, without
  naming the thread.
- App X, at Ask, calls `message_bot` to bot B: as today, B works in a conversation under Ask; B can't forward
  (`message_bot` isn't under a ceiling), so a chain stops there.
- Bot A (Ask mode) asks bot B (Bypass) to run a script: sent, B runs it in its own mode. Same computer, no check.
- Another computer's bot asks bot B here under an `ask` rule: as today, Ask ceiling.

Overlap notices ([overlap notice](../features/work.md#overlap-notice)) follow the same lines: within a domain, the
later-started thread is told and the two may settle it both ways; across domains, only the side that started on this
computer is told, and a note never names an app thread's title to another app.

## What changes in today's rules

| Today | Under domains |
|---|---|
| A thread reaches only threads at its level or below (`peer::check_target` `above`); down is `one_way`. Every thread of this computer is Allow, so this holds back only an app's thread from this computer's (and this computer's answers to it) | replaced by the domain rule: same domain free both ways; across domains the table above (`above` and `one_way` go; `other_domain` and `needs_card` come). Nothing changes between this computer's own threads |
| Between threads, the check is the level only | between two apps' threads, a domain check: a card first |
| `work_status` lists threads at the caller's level or below | lists threads of the caller's domain, plus outside threads the user connected it to |
| Only a routine's run may call `message_bot` from a thread (`work::acting_as`); the 2026-12-14 idea "thread level ≥ its chat's" | any thread of this computer may call `message_bot`; the answer returns to that thread (the routine-run path, `work::run_reply`, generalized) |
| `external::level_of`: an app's thread at its app's level, every other at Allow (#1017) | kept as the domain's level; the ceiling an app thread's turns run under is unchanged |
| Tokenless sessions are one principal (`LOCAL`) | each session is its own domain, keyed by its address (`Sender::Session`) |
| `ask_chat` only for a task the chat handed out | unchanged (it is about whose task it is, not levels) |
| Ceilings for outside callers, `UNDER_CEILING` | unchanged |
| Network rules and letter ceilings | unchanged; another computer is one domain |

## The host: recording and carrying a domain

- **Type**: `access::Domain { Local, App(client_id), Session(address), Cloud(id), Computer(network, computer) }`,
  with `Domain::of_task(&Task)` (from `started_by`: `client` and its `Sender`), `Domain::of_principal(&Principal)` and
  `Domain::of_letter(&Letter)`. `StartedBy` gains the sender kind so an app and a session never share a key
  (`client` alone is `local` for every session).
- **Threads**: a thread's domain is its task's, fixed at launch like its level; a host restart doesn't change it.
- **Connections**: a yes on a card is kept on both tasks (`Task::connected: Vec<thread id>`), ends with either task,
  and is checked under the box lock as `peer::check_target` is today.
- **Requests**: `conversation::Record` gains `from_domain`; a reply is checked against it when it comes back, so an
  answer is framed as its domain's words wherever it lands (chat, conversation, thread).
- **Chains**: a request keeps the domain of whoever started the chain's first hop outside this computer. A turn
  under a ceiling can't send a request on (`UNDER_CEILING`), so an outside domain's request never leaves the
  conversation it opened.
- **Thread `message_bot`**: `acting_as` lets every thread of this computer through; `Back::Local` carries the thread
  as `origin`, and `run_reply` becomes `thread_reply` (wait, time limit and round limit as for routine runs).

## The sandbox comes first

The model holds only while an outside app's thread can't act on the host as the user. An app thread whose agent can
run shell commands without a card (Auto, or Allow without a sandbox) could otherwise reach the host's own API and
leave its domain. So the order is fixed:

1. **Before anything here**: #1036, app threads below Allow run in the app-thread sandbox profile with a token scoped
   to that thread; where the sandbox can't run, Auto falls back to Ask, whose shell commands are each a card. Until
   that is merged, nothing in this plan ships.
2. [Sandbox for outside sources](external-sandbox.md): the sandbox follows the source, not the level (Allow
   included, conversations, sessions, cloud assistants, other computers), as the bot's setting, on by default.
3. Then the domain rules (stages 1 to 4 below).

## App-to-app access rules

Today [access rules](../features/codync-network.md#access-rules) say what a caller may do to a bot (app → bot). No
rule says whether app A may reach app B's threads; that is the owner's next idea, still being shaped. Options for how
it meets the card above:

- **A. Cards only** (this plan's rules): the first message between two apps' threads is a card; the yes lasts for
  that pair of threads.
- **B. Cards that write a rule**: the card offers "this time" or "always for A → B"; "always" adds a row to the rules
  table, which the user can change or remove there.
- **C. Rules only**: a new kind of row (`app:A → app:B`: Deny, Read, Ask, Allow), default Deny, set in the access
  rules sheet; no card.

Recommended: **B**, the card for the moment and the table for what lasts, in the same sheet as today's rules. What
the rule must settle is listed under [open decisions](#open-decisions).

## What stays open

- **A careful bot asking a free one** (same domain): a bot in an asking mode that reads untrusted text can be told,
  by that text, to `message_bot` a bot in Bypass, which acts without asking. Documented in
  [permissions](../architecture/permissions.md) and the user manual: give a bot that reads untrusted content a
  narrow mode and no peers in Bypass, or keep it in a group the user reads.
- **Answers as data**: an outside answer to a thread of this computer is framed as that domain's words, not held to a
  ceiling (a thread has one session and can't switch ceilings per message). A thread that asks an outside domain
  accepts reading its answer, as it would a web page.

## UI

An HTML design comes before any UI code; this lists what it must show.

- **Cross-domain words** in a thread's transcript: the told quote gains its domain ("App X · Ask"), the same chip on
  every client: desktop `WorkThreadTranscript.tsx` (`ToldQuote`), iOS `ThreadChatView.swift` (`ToldFold`), Android
  `ThreadChat.kt` (`ThreadMessage`), TUI `tui/view/thread.rs`. Words from this computer keep today's look.
- **The card** (outside below Allow → this computer, app ↔ app): a permission-style card in the receiving thread,
  naming the sender's domain and level and quoting the message; Allow / Decline. Reuses the approval card.
- **Thread header**: `startedByLine` already names the app; it gains the level.
- **Bot requests** from a thread: the conversation link row names the thread ("· ↪ thread <title>") as in the
  2026-12-14 design.
- Terminal: the same text, `y`/`n` on the card. Website mockups that show a thread (`web/app/components/`) update with
  the clients.

## Analytics

- `cross_domain_message`: `from`, `to` (`local`, `app`, `session`, `cloud`, `computer`), `via` (`tell`, `request`,
  `answer`), `outcome` (`sent`, `carded`, `approved`, `declined`, `refused`), never content.
- `thread_messaged` loses `above` and `one_way`, gains `other_domain` and `needs_card`.
- `thread_message_bot`: a thread's request, `outcome`, the answer's `went` (as `run_replied`).
- Failure events for the Bug fixes dashboard where a stage replaces a check.

## Tests

- Unit (`work::peer`, `access::Domain`): same domain both ways at any levels; app A ↔ app B refused without a
  connection, delivered after; outside below Allow → this computer needs a card; session ≠ app with the same label;
  domain kept across restart.
- Team e2e (`host/tests/team_e2e.rs`, `work_e2e.rs`): a user thread's `message_bot` answer returns to the thread;
  an app thread's request runs under its ceiling and can't forward.
- MCP e2e: two apps' threads on one bot, the card, then a reply both ways; `thread_send` with all-threads scope to
  another app's thread refused.
- Clients: Playwright (desktop), Maestro (phones) for the chip and the card; TUI snapshot.

## Stages

0. **Sandbox for app threads** (prerequisite, its own PR): as [above](#the-sandbox-comes-first).
1. **Domain type, no behavior change**: `access::Domain`, `StartedBy` sender kind, sessions keyed by address;
   analytics carry `domain`. Patch.
2. **One computer, one domain**: `message_bot` from every thread with `thread_reply`; overlap notes both ways
   within a domain (this computer's threads already talk freely, all being Allow). Minor; `hello.trustDomains`.
3. **Across domains**: `other_domain` refusals, the card and connections, answer framing, `work_status` by domain.
   Minor; additive card kind, so no `minApp` raise (older apps show it as an approval they can answer).
4. **Clients and docs**: the chip, the card on iOS, Android, desktop and TUI, website mockups; permissions,
   work, bot collaboration, MCP access, user manual (`web/content/docs/mcp-access.mdx`, `teamwork.mdx`,
   `bots.mdx`). The plan's built parts move to `docs/features/` as they land.

## Open decisions

Recommended answers in bold; "owner" where it waits for the owner. Sandbox decisions are in
[sandbox for outside sources](external-sandbox.md#open-decisions).

1. Sessions: each session its own domain, or part of this computer? **Its own domain.**
2. An app at Allow: trusted like this computer for that bot's threads, no card? **Yes**; it still runs sandboxed
   ([external sandbox](external-sandbox.md#principle-the-source-decides-not-the-level)).
3. The card's reach: one yes per pair of threads for their life, or per message? **Per pair.**
4. App A ↔ app B: a card, or always refused? **A card** (with [app-to-app rules](#app-to-app-access-rules)).
5. Answers from an outside domain into a thread of this computer: data framing without a card, or a card? **Data
   framing.**
6. App-to-app rules ([options](#app-to-app-access-rules)), owner:
   - where they live: **the access rules sheet, beside app → bot rows**;
   - the default: **Deny** (a card asks);
   - one way or both ways: **one way per row** (A → B and B → A are separate);
   - levels: **Read, Ask, Allow** (Auto adds nothing between two outside parties);
   - whether sessions, cloud assistants and other computers take part: **yes, any outside domain**;
   - per bot or for every bot: **for every bot, narrowed per bot later if asked**;
   - whether a refused side sees the other exists: **no** (refused without naming it, as `above` today);
   - whether the user sees messages between apps: **yes, in both threads, marked with both domains**.
7. Cards and rules together: **B** above, owner.
8. One plan or two: **two**, this page and [sandbox for outside sources](external-sandbox.md), linked both ways.
