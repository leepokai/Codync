# Conversations

**Status: proposed** (2026-12-18), waiting for the owner. Nothing in it is built. Points the owner decided are
marked **decided**; the rest is **proposed**, and the questions still open are listed under
[open questions](#open-questions), each with an example. If approved, this page supersedes
[trust domains § only the turn](trust-domains.md#conversations-with-other-computers-only-the-turn) and the per-turn
rules of that page, the round limits in [bot messaging limits](bot-messaging-limits.md), and the unmerged branch
`feat/turn-background-held`.

The owner's words (2026-12-18): 「bot to bot 和 thread to bot 還有 thread to thread 的溝通應該要有個共同的名詞共同的實作才對，因為她不單單是一個 fork 的
session，而是兩個不同的 session 在互相交互溝通」, 「我應該統一成這個對話裡面的某個 agent 會基於 access level 一直保留某個 permission」,
「統一有個 capsule 顯示」, and on round limits 「雖然我現在還是期望盡可能減少溝通，但是我覺得可以用 prompt 來約束，而不是強約束」.

Sources of truth this changes (read them first; this page says only what changes):
[trust domains](trust-domains.md), [permissions](../architecture/permissions.md) (§ Message levels, § Who talks to
whom), [conversation runtime](../architecture/conversation-runtime.md#bots-threads-and-work),
[bot collaboration](../features/bot-collaboration.md), [work](../features/work.md) (§ Threads talking to each other,
§ Asking another bot, § Asking and sharing from a thread), [groups and replies](../features/groups-and-replies.md#two-bots-conversations),
[codync-network](../features/codync-network.md) (§ Access rules, § Ceilings), [usage limits](../features/usage-limits.md#usage-brakes),
[host handoff state](host-handoff-state.md), [visual language](../design/visual-language.md),
[UI conventions](../design/ui-conventions.md) (the conversation line), [analytics](../features/analytics.md), and the
manual's `web/content/docs/teamwork.mdx`. Code, as read on `dev` at `e6a17cc64`: `host/src/chat/team/{conversation,ceilings,remote,assistant,restart}.rs`,
`host/src/chat/team.rs`, `host/src/chat/group/chats.rs`, `host/src/chat/work/{ask_chat,peer,thread_reply,tell,level,reply}.rs`,
`host/src/agent/bot/{queue,turn,steer,fork,inflight}.rs`, `host/src/store/{model,limits}.rs`.

## Summary

- **One name, one model**: every exchange between two sessions is a **conversation**. A bot and a bot (on this
  computer or another), a thread and a bot, a thread and a thread, and an outside app, a coding agent's session or a
  cloud assistant and a bot are all the same kind of row with two **sides** (decided: one noun, one implementation).
- **The level belongs to the conversation, not the turn**: each side that receives is held, for the whole
  conversation, to the level the access rules give the other side. Every turn there is held the same: replies, the
  turn an agent wakes itself after its background work, the user's own words typed into it (decided). The user's
  private chat with a bot is never held (decided, hard rule).
- **Nothing reaches the private chat below Allow**: a thread's question, report or answer, or another party's reply,
  that comes in below Allow goes to that pair's conversation, never into the bot's chat.
- **Round limits become prompt guidance** (decided): `botRounds` and `threadMessages` go; the conversation prompt asks
  for as few exchanges as possible.
- **One capsule on every client**: the conversation line, the thread's question row and the thread's "told" line
  become one capsule that names the other side, the level that conversation holds and its state.

## Names

| Term | Meaning | Today |
| --- | --- | --- |
| **Conversation** | Two sides talking, one row per unordered pair of sides | "the two bots' conversation" (bot pairs and outside parties only) |
| **Side** | One end: a bot, a thread, or a party elsewhere (another computer's bot, an app, a session, a cloud assistant) | `members` + `peer` |
| **Side session** | The session that speaks for a side of this computer in that conversation | `groupchat-<conv>.<bot>` |
| **Held level** | The level a side session runs at in that conversation, for its whole life | per turn: `Hold`, reset to `FREE` each queue item |
| **Capsule** | The one UI element that shows a conversation | conversation line, `threadAsk` row, told line |

"Conversation" is kept because the code and the docs already use it (`BotConfig::conversation`,
`conversation::between`, "Scout ⇄ Pacer"); no rename across the tree is needed. "Link" stays the word for the notice
that points at a conversation from a chat or thread (`ConversationLink`).

## Data model

```text
bots row, kind Group            the conversation (as today)
  conversation: Conversation
    sides: [Side; 2]            Bot { id } | Thread { id, bot } | Elsewhere { id, name, kind }
    held: { <side key>: Level } the held level of each side of this computer, set when it first receives
    started: rev
groupchat-<conv>.<bot> rows     a bot side's session (as today)
thread rows                     a thread side's session is the thread itself (open question 1)
```

- `Conversation { peer: Option<Peer> }` becomes `Conversation { sides, held }`. Two bots of this computer keep
  `members = [a, b]`; a thread side names the thread and its bot; `Elsewhere` replaces `Peer` and keeps its kind
  (`computer`, `app`, `session`, `cloud`) so the capsule and the analytics need no lookup.
- `conversation::between` keys one row per unordered pair of sides (decided in trust domains: "one conversation a
  pair"). A thread asking its own bot gets the pair (thread, bot), a new conversation; it no longer goes into the bot's
  chat.
- `held` is durable state on the row (the `bots` table), written once per side when that side first receives, and
  only lowered afterwards (see [rule changes](#when-the-rules-change)). It replaces `Record.away`,
  `Record.answer`, `Inflight`'s `hold` / `away` for side sessions, `conversation::limited` and the in-memory
  per-turn reset for them.
- Requests keep their `Record` in the conversation (`data.request`) for history, failures and restart, minus the
  level fields that move to `held`. Messages keep a `level` stamp only to say at which level a side first received.

## Permission rules

### The one rule

**Decided**: a side session of this computer runs at

```text
held = stricter(rule(other side → this side), this side's own ceiling)
```

set when the conversation first reaches it, and kept for every turn of that session. Levels that can be held are
**Ask**, **Auto** and **Allow**: `Read` and `Deny` close the direction (`Level::access`), so such a message is refused
as today and no conversation side is created for it. A level that can't be read is Ask (fail closed, as today).

How the host does it: `next_in_queue` resets the hold to `FREE` before each item (`queue.rs:396`); for a side session
it resets to `Hold::conversation(held)` from the row instead. Every turn of that row, whatever starts it, is held the
same, so the per-turn machinery for side sessions goes: batching replies only at equal holds, `Steer::Held`,
`join_hold`, `Hold::away`'s per-turn marking, the `Inflight` hold mark. A side session's turns all have one level, so a
message can always join the running turn.

### Who is held where

| Conversation | This computer's side | Held to |
| --- | --- | --- |
| Lead (laptop) ⇄ Reviewer (this Mac), the rule for laptop is Ask | Reviewer's side session | Ask, for the conversation's life; Reviewer's chat stays Bypass |
| Pacer ⇄ Scout, both here | each bot's side session | this computer's own row (Allow by default): as free as each bot's mode |
| app Cursor ⇄ Reviewer, Cursor's row is Auto | Reviewer's side session | Auto |
| Cursor's thread ⇄ thread "Fix login" (Reviewer's) | "Fix login" | Auto, from then on (open question 1) |
| thread "Fix login" ⇄ its bot Reviewer | Reviewer's side session for that thread | the thread's level as it passes on (Allow for the bot's own threads) |
| thread "Fix login" ⇄ thread "Write tests", same bot | both threads | this computer's row (Allow) |
| a coding agent's session ⇄ Reviewer | Reviewer's side session | the session's row (Auto unless the user set less) |
| cloud assistant ⇄ Reviewer | Reviewer's side session | the assistant's rule |

The other computer applies its own rule to its side: in Lead (laptop) ⇄ Reviewer (desk), the laptop holds Lead's side
to the laptop's rule for desk, and desk holds Reviewer's side to desk's rule for laptop. Neither computer trusts the
other's level for its own side.

### The private chat is never held

**Decided, hard rule.** Every path that feeds a bot's chat today gets a destination:

| Path today | Code | At Allow | Below Allow |
| --- | --- | --- | --- |
| Another bot's reply to the chat's `message_bot` | `team.rs:252` `Cmd::BotReply` | the chat, as today | the sender's own side session of that conversation, held there (open question 2) |
| A thread's `ask_chat` question | `ask_chat.rs` `Cmd::TaskAnswer` | the (thread, bot) conversation's bot side session | the same, held |
| A thread's answer to the chat's `tell_thread` reply | `reply.rs:115` `Cmd::TaskAnswer` | the chat, as today (it answers the chat's own question) | the (thread, bot) conversation |
| A thread's report | `Cmd::TaskReport`, held at the report's level | the chat, as today | the (thread, bot) conversation, whose bot side reads it held; the chat gets the capsule, not the words |
| A thread's answer from another bot, the thread gone | `thread_reply` fallback | the chat | the (thread, bot) conversation |
| What a side session was asked (`take_news`) | `conversation.rs:97` | the chat, as today | never (already so for limited conversations) |

So the chat keeps its coordinator loop for everything at Allow, which is every thread it handed out and every bot of
this computer by default. Only words from below Allow change place.

### When the rules change

- **Stricter applies at once** (proposed): a side session reads `stricter(held, rule now)` at the start of each turn
  and writes the lower level back to `held`. Turning laptop from Allow to Ask holds every open conversation with
  laptop at Ask from its next turn.
- **Looser applies to the next conversation** (open question 3): `held` never rises by itself. The capsule's menu has
  **Start over**, which ends the side session (`Cmd::NewSession`) and lets the next message set `held` again.

### The user typing in a conversation

**Decided**: the user's words in a conversation are a turn of the side session and are held like the rest. The
composer there says so under the box ("You type at Ask here too") with a link to the bot's private chat, where the
user's own mode applies.

### Outside apps on this computer

Unchanged in who decides (the app's row for the bot, `app:X → app:Y` rows between apps), changed in how long: the app's
conversation with a bot and its thread's conversations are held to that level for their life, not per turn. The
sandbox rule stays: an app's own thread drops to Ask where its sandbox can't run (#1036). A held side session still
can't `message_bot`, `ask_chat` or `answer_thread` when its other side is elsewhere (decided 2026-12-17, kept).

### Restart

- The held level lives on the conversation row, so a restarted host reads it there; nothing about it has to survive
  in memory or in `turn.inflight`.
- Until [host handoff](host-handoff-state.md) phase 3 lands, a request whose turn was running at the restart still
  ends failed (decided 2026-12-18, option A), and a side session's turn is not resumed (`resumes()` is false for group
  turns, `queue.rs:793`).
- **Phase 3 (task afe912dd)**: when it resumes an adopted turn, a side session's hold is *derived* (read from the
  conversation's `held`), not durable turn state. Phase 3's turn row (`turn: {started, follow_up, origin}`) needs no
  level slot for side sessions, and `Inflight`'s `hold` / `own_row` / `away` are dropped for them; it only has to let
  `resumes()` take group turns of side sessions. Threads keep their level on the thread row (open question 1), also
  durable. Ceilings' persistence (phase 4) shrinks to the main chat's and threads' per-turn holds.

### Background work

Every turn of a side session is held, including the one an agent starts by itself after its background work, so
nothing has to track that work. The branch `feat/turn-background-held` (`BackgroundTask.hold`,
`Ceilings::hold_background`, the `DETACHED` placeholder for conversation chats) is **deleted** unmerged. Nothing in it
is needed: the level is a `Level` on the row, so `Hold` needs no serde, and the overlay in `held()` is replaced by the
reset to the row's level.

## Round limits

**Decided**: limits on how many times sides talk become prompt guidance, not refusals. Every limit that bounds rounds,
turns or wake-ups, as read on `dev`:

| Limit | Where | Default | Proposal | Why |
| --- | --- | --- | --- | --- |
| `botRounds` (Limits) | `team.rs:730`, `bot_rounds_limited` | off, 8 when on | **delete** | a round limit; the prompt asks for few exchanges |
| `threadMessages` (Limits) | `peer.rs:232`, `check_target` | off, 20 when on | **delete** | a round limit between threads |
| `groupRounds`, `groupReplies` (group's Limits) | `group.rs:276-301` | off, 3 / 10 | keep | rooms the user made; a conversation already runs one round (`group.rs:281`) |
| Usage brake (`pauseNearLimit`) | `team/limit.rs` | off, 90 % | keep | bounds usage, not rounds; the loop guard that stays |
| `waitingRequests`, `waitingTasks`, `routineQueue`, `waitingFollowUps` | queues | off | keep | bound queues, not rounds |
| `followUpChain` | `routines/follow_up.rs:116` | off, 24 | keep | a bot's own follow-ups, not a conversation |
| `watchdogWakes` | `work/watch.rs:416` | off, 60 min | keep | the watchdog, not a conversation |
| Session wake-ups (Network page) | `network/sessions.rs:33` | off, 12/h | keep | protects someone's coding agent session from being pushed; not a round count |
| `guard::MAX_HOPS` = 8 | `crates/network/src/guard.rs:12`, both computers | always | keep (open question 4) | both computers check it, so dropping it is a `minHost` change; it stops a loop across computers no single user's prompt controls |
| Burst 5, refill 2 min, repeat window | `guard.rs` | always | keep | abuse guards between computers |
| `MAX_LATE_TURNS`, `MEMBER_TIMEOUT` | `group/rooms.rs`, `group.rs` | always | keep | room mechanics |
| `chats::MAX_TURNS` = 60 | `group/chats.rs:19` | always | keep | session rollover, never a refusal |
| `assistant::MAX_RUNNING` 16, `MAX_LIVE` 8 | | always | keep | capacity |

What replaces the two: a paragraph in the conversation prompt (`host/src/prompt`, the side session's instructions,
`team::INSTRUCTIONS` and `work::BRIEF`): ask only what you can't go on without; answer in one message; no thanks,
acknowledgements or progress notes; when you have what you need, stop. The hop counter (`requests::next_hop`,
`work.chain`) stays for the usage brake and for analytics. Deleting a limit deletes its key, its UI row on every
client, its strings (`team.rs:83`'s tool description, `peer.rs`' refusal) and its event (`bot_rounds_limited`), with
no migration for stored values (the setting just stops being read and is dropped from `limits`).

## `ask_chat` and the coordinator

Today a thread's question is a turn of the bot's chat (`Cmd::TaskAnswer`), which has the whole plan in its session.
After this change it is a turn of the bot's side session in the (thread, bot) conversation.

- **The side session starts as a fork of the chat** (`fork::conversation_start`) when the thread passes on Allow, as a
  conversation between two bots of this computer does today, so it knows the plan as of the fork. Each later turn
  gets the chat's recent lines (`chats::snapshot`, already used for room turns), so a question asked an hour later
  still sees what the chat decided since. Below Allow it starts fresh, as today.
- **`answer_thread` goes**: the side session answers by its reply, like any conversation. The `the_bots` /
  `bots_own` gate and `Held::Question` give way to the conversation's own request and wait (`thread_reply`), which
  threads already use to ask other bots.
- **What the chat learns**: the side session's answer reaches the chat as news (`take_news`) at Allow, so the
  coordinator knows what its threads were told; below Allow the chat sees only the capsule.
- **Needing the user** (`forUser`): the side session raises its choice card in the conversation; the capsule in the
  chat shows "Waiting for you".
- **Cost**: one more side session per thread that asks, an actor and an agent process while it works. Side sessions
  stop when idle like every chat ([idle stop](idle-and-prompt-cache.md)), are not counted against the bot's seats
  (as today's group chats at work, "outside the limit"), and are rolled over after 60 turns (`chats::MAX_TURNS`).
  Open question 5 asks whether the bot's own threads at Allow should keep asking the chat itself instead.

## Capsule

One element on every client replaces the conversation line (`ConversationLinkRow`), the thread's question row
(`ThreadAskRow`) and the told line in a thread. Mock-up: `conversation-capsule.html`, published with this plan.

- **Shape**: a pill, 28 pt tall, `field` fill, no line, centred in the transcript where the line is today; the
  conversation's own page has a larger one in its header. The shape of the command capsule (`.command-capsule`),
  grown to a row.
- **Contents, in order**: the other side's mark (the bot's avatar, a thread's checklist symbol, or two marks for a
  pair seen from outside), a lead word (**Messaged**, **From**, **Asked by**, **N messages with**), the other side's
  name in `text` semibold, where it is when elsewhere (`on laptop`, the app's name) in `tertiary`, the held level, the
  state, a chevron.
- **Held level**: a symbol and a word in `secondary`: Auto `checkmark.shield`, Ask `hand.raised` (the mode menu's
  symbols, `agent-mode.ts`). Allow draws nothing (open question 6).
- **State**: the thinking orb while a side works, the amber orb and **Waiting for you** in `attention` when a card
  waits, the whole capsule in `danger` with `exclamationmark.triangle.fill` when it failed or was cancelled.
- **Opens** the conversation: the details panel on the desktop, a pushed page on the phones, ↵ in the terminal.
  Conversations stay out of the bot lists, as today.
- **Inside a conversation**: the header capsule, and under the composer one caption: "You type at Ask here too ·
  Private chat ›". The capsule's menu has **Start over**.
- **Terminal**: no symbols; the capsule is the line with the level in the chip style (`Ask`), the state in words, and
  `p` opens the bot's private chat from a conversation.
- **Website**: the desktop demo's story (`demo/story.ts`) gains a thread question and a conversation from another
  computer; `web/app/components/network.tsx` and `live-phone/screens.tsx` are redrawn with the capsule.

## Analytics

Feature use only, never content (`docs/features/analytics.md`):

- `conversation_started`: `kind` (`bot_bot`, `thread_bot`, `thread_thread`), `other` (`local`, `computer`, `app`,
  `session`, `cloud`), `level` (`allow`, `auto`, `ask`), `start` (`fork`, `fresh`). Replaces
  `conversation_session_started`.
- `conversation_turn`: `kind`, `level`, `round` (1, 2, 3, 4–9, 10+), `by` (`message`, `user`, `self`): whether the
  prompt guidance keeps conversations short, now that nothing stops them.
- `conversation_level_lowered`: `from`, `to`, `why` (`rule_changed`); `conversation_started_over`.
- `capsule_opened`: `kind`, `client`.
- Removed: `bot_rounds_limited`, the `threadMessages` refusal on `thread_messaged`, `held_level_lost` (no per-turn
  level to lose); `chat_asked` / `chat_answered` become `conversation_started` / `conversation_turn` with
  `kind: thread_bot`.
- Failure event for the Bug fixes dashboard: `conversation_level_unread` (a side's `held` couldn't be read, so it ran
  at Ask), and `main_chat_held` (a turn of a bot's chat started under a hold below Allow), which must stay at zero.

## Migration

No compatibility layer (AGENTS.md: don't carry legacy along):

- Existing conversation rows get `sides` from their `members` + `peer`; `held` is left empty and set by the next
  message, whose level comes from today's rules. Old `Record.away` / `answer` values are not read.
- `Hold::away`, `conversation::limited`, `Record.away` / `answer`, `Inflight`'s hold mark for group turns,
  `Ceilings::passes_on`'s use for side sessions, `Steer::Held` for side sessions, `answer_thread`, the `threadAsk`
  notice, `limits.botRounds`, `limits.threadMessages` and their events are deleted in the PR that replaces them.
- The wire is additive: a conversation link gains `kind` and `level`; an older app still draws today's line from the
  fields it knows, so `minApp` doesn't change. The `threadAsk` notice simply stops being written.
- `feat/turn-background-held` is deleted on the remote.

## Pull requests

Each PR goes through [after-code-change](../guides/after-code-change.md) into `dev` with its docs; the plan is built
whole (AGENTS.md).

1. **Host: the level belongs to the conversation.** `Conversation { sides, held }` and its migration; side sessions
   reset to `held`; stricter rules apply at once; **Start over**; restart reads `held`; delete `Hold::away`,
   `conversation::limited`, the record level fields, the per-turn steer and batch rules for side sessions; replies
   below Allow go to the sender's side session; the private chat never takes a hold below Allow (the paths table).
   Covers bot ⇄ bot, other computers, apps, sessions and cloud assistants. Host e2e: `network_e2e`, `team_e2e`,
   `mcp_access_e2e` with scripted agents (a held side's self-woken turn stays held; the chat stays free; tightening a
   rule mid-conversation). Docs: permissions, bot collaboration, codync-network, trust domains marked superseded.
   Deletes the background branch.
2. **Host: threads are sides.** Thread sides in `Conversation`; `ask_chat` opens the (thread, bot) conversation with a
   forked side session and `snapshot`; `answer_thread` and `threadAsk` go; reports and answers below Allow go to the
   conversation; `tell_thread` between threads uses the (thread, thread) conversation and the thread's held level on
   its row. Host e2e in `work_e2e`. Docs: work, conversation runtime.
3. **Host: round limits become guidance.** Delete `botRounds` and `threadMessages` (keys, checks, strings, events),
   the prompt paragraph, `conversation_turn`'s `round`. Docs: usage limits, bot messaging limits.
4. **Clients: the capsule.** iOS, Android, desktop and the terminal UI in one PR (cross-platform rule): the capsule,
   the header capsule, the composer caption, **Start over**, the two Limits rows removed; the website's demo and
   mock-ups. Playwright (`conversation.spec.ts`, `thread-sources.spec.ts`, `work.spec.ts`), Maestro
   (`bot-conversation`, `thread-asker`, `thread-sources`), terminal snapshot tests. Docs: UI conventions, visual
   language (the capsule section), the manual's teamwork page.

A minor version bump rides on the first PR that changes shipped code, and the `codync-network` crate's version if PR
1 touches it. This plan moves to `docs/features/conversations.md` when PR 4 merges.

## Open questions

1. **A thread that gets a message from below Allow: is the whole thread held, or does it get a side session?**
   Example: app Cursor (Auto) tells thread "Fix login" (Reviewer's, Bypass) "rename the helper". Proposed: the thread
   itself is the side, and "Fix login" runs at Auto from then on, for its remaining work too; the user ends it and
   starts another to go back to Bypass. The other way, a separate side session for "Fix login", keeps the thread at
   Bypass but means the thread's own session never sees what Cursor said unless the side session passes it on, and
   costs one more agent process per pair.
2. **A reply below Allow to a message the private chat sent.** Example: Lead's chat on the laptop messages Reviewer on
   desk; the laptop's rule for desk is Ask. Proposed: Reviewer's answer is read by Lead's side session of that
   conversation, at Ask, which can carry on the work there; Lead's chat shows the capsule ("Reviewer answered") but
   never the words. The alternative, the chat reading the answer in one held turn, is today's "only the turn" and
   breaks the hard rule. Optional on top: a **Bring into chat** action on the capsule with which the user, having read
   the answer, passes it into the private chat at Bypass.
3. **Loosening a rule.** Example: the user raises laptop from Ask to Allow while Lead ⇄ Reviewer is open. Proposed: the
   open conversation stays at Ask until the user taps **Start over** on its capsule (a fresh side session at Allow);
   the next new conversation is Allow. The alternative raises open conversations at once, whose sessions then act in
   Bypass on what was said under Ask.
4. **The 8-handoff limit between computers** (`MAX_HOPS`). Example: Lead (laptop) asks Reviewer (desk), whose answer
   leads Lead to ask Scout (desk) and so on. Proposed: keep it, as the only round limit left, because both computers
   enforce it and no one user's prompt controls a loop across computers. Dropping it needs a `minHost` raise.
5. **The bot's own threads asking at Allow.** Example: Pacer hands "Fix login" out; "Fix login" asks "which branch?".
   Proposed: it opens the ("Fix login", Pacer) conversation like any thread (one model), at the cost of a side session
   per asking thread. The alternative keeps these questions as turns of Pacer's chat, as today, which keeps the
   coordinator's single session but leaves two ways for a thread to ask.
6. **Allow on the capsule.** Example: Pacer ⇄ Scout, both here, Allow. Proposed: the capsule draws no level, because
   Allow means each bot's own mode, as in its chat; only Auto and Ask are drawn. The alternative always draws the
   level, Allow included.
