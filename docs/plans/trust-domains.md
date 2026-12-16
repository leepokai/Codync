# Trust domains

**Status: planned**, not built. Who may talk to whom was decided by the owner on 2026-12-17; how the host does it is
proposed here and checked against the code on `dev` (2026-12-17). Each point is marked **decided** (the owner's) or
**proposed** (this plan's, open to change). This page covers only how threads, chats and bots talk to each other. The
sandbox is out of its scope ("先暫時不管 Sandbox 規劃，純粹管 thread to bot 和 bot 之間的溝通"); its plan is
[sandbox for outside sources](external-sandbox.md), unchanged by this page.

Sources of truth this changes (read them first; this page only says what changes):
[permissions](../architecture/permissions.md) (levels, a thread's level, host tools under a ceiling, who talks to
whom), [work: who talks to whom](../features/work.md#who-talks-to-whom), [overlap notice](../features/work.md#overlap-notice)
and [asking from a thread](../features/work.md#asking-and-sharing-from-a-thread),
[bot collaboration](../features/bot-collaboration.md#how-a-message-runs), [MCP access](../features/mcp-access.md#who-is-calling),
[codync-network access rules](../features/codync-network.md#access-rules) and
[ceilings](../features/codync-network.md#ceilings-auto-and-ask), [thread communication](../design/thread-communication.md),
[compatibility](../reference/compatibility.md), [analytics](../features/analytics.md#adding-a-feature). Code:
`host/src/chat/work/{peer,external,ask_chat,run_reply,tools,overlap,tell}.rs`,
`host/src/chat/team/{ceilings,conversation,assistant}.rs`, `host/src/agent/bot/{queue,turn,steer,modes}.rs`.

## The one rule

**Decided**: a message carries its source's level. The side that gets it handles it in a turn held to
`min(the message's level, its own mode)`. Answers follow the same rule. This one rule replaces both checks between
threads today: `peer::check_target`'s `above` (a thread can't message one above its level) and `one_way` (a message
down can't ask for an answer). Nothing is refused for being lower; it is handled lower instead.

- **Level** is the scale of the [access rules](../features/codync-network.md#access-rules):
  `deny < read < ask < auto < allow`. As a ceiling ([levels](../architecture/permissions.md#levels)): at Ask every
  request the agent makes is a card; at Auto the agent's own auto mode runs and what it asks is a card; at Allow the
  agent's own mode decides.
- **This computer is Allow.** The user, every bot's chat, group chats, two-bot conversations, and every thread the
  user, a bot or a routine started send at Allow. So on this computer the rule changes nothing: no one checks anyone,
  and each recipient works in its own mode (decided).
- **An outside app sends at its level** on the bot the message reaches: its row in the access rules, `app:<id> → bot`.
- **Only that turn is held** (decided). Once the turn that handles the message ends, the recipient works in its own
  mode again.
- **Read and Deny send nothing** (decided). A thread never runs at either, and an access-rule row at either refuses.
- **No check inside one app** (decided): app X's threads talk to each other as this computer's do.

## Rules

| From → to | Delivered | The recipient's turn | Decided |
|---|---|---|---|
| A thread of this computer → a thread of the same bot (`tell_thread`) | always, `reply` allowed | its own mode | yes |
| A thread the chat handed out, the user opened or an app started → its bot's chat (`ask_chat`) | always; the answer goes back to that thread | `min` | yes |
| A chat or thread → another bot's thread | never: it messages that bot, which decides whether to pass it on | — | yes |
| A thread of this computer → another bot (`message_bot`) | when it needs that bot's knowledge to go on (prompt rule); the answer goes back to that thread | the other bot's own mode | yes |
| App X → a thread of this computer, X at Allow | always, no card, marked as X's words | its own mode | yes |
| App X → a thread of this computer, X at Auto or Ask | always, no card, marked as X's words | `min`: Auto or Ask for that turn | yes |
| App X's thread on bot A → bot B (`message_bot`) | as X's row for **bot B** says (not its row for A) | `min` with X's row for B | yes |
| App X → app Y's thread | only through an app-to-app rule; none yet: a card | `min` | yes |
| App X's thread → another of X's threads | always | its own mode | yes |
| Read or Deny | refused | — | yes |

## Examples

This computer:

- **Your thread asks the bot.** You opened "Fix login" on bot Ann yourself. It calls
  `ask_chat("Which login provider do we use in production?")`. Today that is refused (`not_handed_out`: only the
  chat's own tasks may ask). Now Ann's chat takes it as a turn of its own, answers from its chat and memory, and the
  answer comes back to "Fix login" as a message. Both are Allow: nothing is lowered.
- **Two of Ann's threads ask Bob.** "Fix login" and "Refactor auth" each call `message_bot(Bob, …)`. Both requests
  go into the one Ann ⇄ Bob conversation, Bob answers them one at a time, each marked with the thread that asked
  ("Ann's thread "Fix login" asks: …"), and each answer goes back to its own thread. The second, a long job, Bob takes
  on with `add_task` from that conversation; its report answers the request when it ends.
- **No direct line to another bot's thread.** "Fix login" wants to tell Bob's thread "Deploy" something: there is no
  tool for that (`work_status` lists only Ann's threads, and `message_bot` takes only a bot). It messages Bob, and Bob
  decides whether to `tell_thread` its own thread.
- **When not to ask.** "Fix login" finished a step and wants Bob to know: it says nothing. A thread messages another
  bot only when it needs that bot's knowledge or information to go on, never to report progress or as an FYI.
- **A careful thread and a free one.** "Fix login" runs in Bypass and "Review" in an asking mode, both opened by you.
  They message each other both ways, `reply` included; each works in its own mode.

An outside app X:

- **X at Allow.** X's thread tells your "Fix login" "the API moved to v2". It is delivered without a card, shown as
  X's words ("App X · Allow"), and "Fix login" works on it in Bypass, as it is set.
- **X at Ask.** The same message is delivered without a card. The turn that handles it runs at Ask: "Fix login"'s
  agent is switched to its asking mode for that turn, so every command it wants to run is a card in Ann's chat, and
  it may call only the host tools that read or answer the user, plus the messaging ones below. Once that turn ends,
  "Fix login" is in Bypass again.
- **X at Auto.** As at Ask, but the turn runs in the agent's own auto mode ([open decision 1](#open-decisions)).
- **An answer back.** "Fix login" (Allow) asks X's thread (Ask) with `reply`. Today that is refused (`one_way`). Now
  X's thread answers, and "Fix login" handles the answer in a turn held to Ask.
- **X asks the bot.** X's thread on Ann, at Ask, calls `ask_chat("Has the user picked a database?")`. Ann's chat
  answers it in a turn held to Ask, and may answer from what the user said in their own chat with Ann (decided, with
  the risk known: [what stays open](#what-stays-open)). After that turn Ann's chat works in its own mode again.
- **X asks another bot.** X's thread on Ann, at Ask, calls `message_bot(Bob, …)`. X's row for Bob is Allow: Bob works
  on it as it is set. Were X's row for Bob Read or Deny, the call would be refused, whatever X's row for Ann.
- **Two apps.** X's thread tells Y's thread something, and no rule lets X reach Y. The message is held and the user
  gets a card: "App X's thread "Sync docs" wants to send app Y's thread "Write tests": …", with **This time**,
  **Always** and **Decline**. This time delivers that message. Always delivers it and writes the row `app:X → app:Y`
  to the access rules, where the user can change or delete it. Decline refuses it, and X's thread hears so. A message
  from Y back to X is the other direction and needs its own rule ([open decision 3](#open-decisions)).

## Domains

A **trust domain** is a set of senders the host treats as one party: inside it nothing is checked.

| Domain | Members | Its level toward a bot here |
|---|---|---|
| **This computer** | the user, every bot's chat, group chats and two-bot conversations, threads the user, a bot or a routine started, routine runs | Allow |
| **One outside app** (per MCP client id, `app:<id>`) | its own calls and every thread it started (`Task::started_by.client`) | its row for that bot (`Principal::level_in`), narrowed by the call's `accessLimit` |
| **One coding agent session**, **one cloud assistant**, **one other computer** | as today | their rows and network rules, unchanged ([open decision 5](#open-decisions)) |

The 2026-12-17 decisions name outside apps. Sessions and cloud assistants start threads over the same MCP tools, so
this plan treats them as apps, each its own domain (proposed, open decision 5). That needs a key of its own per
session: `StartedBy` gains the sender's kind and a session's address, since `client` alone is `local` for every session
without a token, and "no check inside one app" would take them all for one. Another computer keeps its network
rules as they are: a request from there still holds every later turn of its conversation to its ceiling
([ceilings](../features/codync-network.md#ceilings-auto-and-ask)), and the rule that the user's own chat is shared only
with computers at `allow` stays (that conversation never starts as a copy of the chat). Only an app's thread asking
its own bot's chat may get the chat's private content (decided).

## What changes in today's rules

| Today | Under this plan |
|---|---|
| A thread messages only threads at its level or below (`above`); down, it can't ask for an answer (`one_way`) | any thread of the bot, both ways; the recipient's turn is held to `min` |
| `ask_chat` only for a task the chat handed out (`not_handed_out`); not under a ceiling | also threads the user opened or an app started; under a ceiling it carries the level, and the chat's turn is held to it |
| `answer_thread` refuses a thread the user started (`users`) | it answers any thread's open question; telling such a thread anything else stays refused |
| `message_bot` from a thread only for a routine's run (`work::acting_as`, `work::run_reply`) | from any thread; the answer goes back to that thread |
| An app's thread below Allow can't reach a thread without a ceiling, and an app's `thread_send` is refused above its level (`access::within`, `mode_escalation_denied`) | its message is delivered, held to `min`; `thread_steer`, `thread_interrupt` and answering cards keep `within` |
| Two apps' threads at the same level talk freely | only through an app-to-app rule, a card first |
| Overlap notice: the higher of two levels is told, the lower isn't | proposed: the later-started thread is told, as at one level; where that is an app's thread that may not list the other, the other is told instead ([below](#who-sees-whom)) |
| A turn under a ceiling can't call `ask_chat`, `message_bot` or `answer_thread` (`UNDER_CEILING`) | an app's thread, and a turn held by a message's level, can; what it sends carries the level ([below](#what-a-held-turn-sends-on)). A turn held by its conversation still can't |
| Sessions without a token are one principal (`local`) | proposed ([open decision 5](#open-decisions)): each session its own domain, keyed by its address (`Sender::Session`) |
| Network rules, letter ceilings, conversations with other computers | unchanged |

## How the host does it

Proposed throughout, unless marked decided.

### A message's level

- **Stamped on the entry.** Every message a thread or chat gets from another party keeps its level in its `data`
  (`level`, beside `fromThread`, `mcp` or `relay`), and a request in a conversation keeps it on its record
  (`conversation::Record`). It is never kept only in memory, so a restart, a fallback agent and a resend can work it
  out again.
- **What a message carries** is the lower of:
  - the sender's domain level toward the recipient's bot: Allow for this computer; for app X its row for that bot,
    read when the message is sent (decided: the row for the bot the message reaches, not the one the thread is on),
    as the app's own `message_bot` reads it (`Asker::level_on`); and
  - the **carried level** of the sending turn: the lowest level among the messages that turn is handling, Allow when
    it handles none (below).

  So "Fix login" (Allow) handling X's message at Ask, and telling "Review" about it, sends at Ask. Without the
  second part a held turn could pass X's words on at Allow.

### The turn's ceiling

- **One ceiling a turn**: the lower of the thread's own ceiling (`work::ceiling_of`: an app's thread at its level,
  every other thread at Allow) and the levels stamped on the entries the turn handles.
- **Worked out in one place**, `Actor::hold_to_ceiling` (`agent/bot/turn.rs`). Today it sets only the thread's own
  ceiling, and runs twice a turn (`begin_task_source`, and again in `ensure_session` once a fallback agent is chosen),
  each time overwriting what the queue set. It takes the entries' levels into account instead, so the fallback agent
  works under the same ceiling. A bot's chat sets it when its queue takes the item, as for another computer's replies
  today (`next_in_queue`, `BotReply::access`).
- **The rest stays as it is**: the agent's mode is lowered for the turn (`sync_mode_under`, `Modes::under`), nothing
  is approved for it (`Ceilings::own_action`), and it may call only the tools a ceiling lets through. Next, the queue
  sets the ceiling back to Allow (`next_in_queue`), and the session's own mode comes back before its next turn
  (`lowered_from`). That is the decided "only that turn".
- **Background work** the held turn left running is held to its ceiling until the next item in the queue, as today.

### Messages that arrive while a turn runs

- **Joining the running turn** (`steer`: `Actor::hand_to_agent`, `_session/steering`) only when the message's level is
  at or above the turn's ceiling: the turn is already as strict as the message needs. Your turn at Allow
  never takes X's message at Ask. While "Fix login" runs a turn at Ask for X, your message waits as any does; Send now
  hands it into that turn, where it is worked on at Ask too.
- **Never stopping a turn for it.** A message below the running turn's ceiling waits and runs as a turn of its own
  once that turn ends, as a message from another thread already never stops a turn (`work::never_interrupts`). An
  app's `thread_send` with `mode: "steer"` follows both rules.
- **Several messages waiting**: in the order they came. Consecutive ones with the same level are one turn, as today's user
  messages are; a different level starts a new turn, as another computer's replies already do (`Queued::BotReply`
  batches only replies at one level). So your waiting message and X's never open one turn together.
- **The task stays open** while such a message waits (`thread::unheard` counts every queued message), so a thread
  doesn't report before it has handled it. If that turn is the task's last, its last message is the report
  ([below](#what-a-held-turn-sends-on)).

### What a held turn sends on

Every way a held turn's words leave it carries its level, or is refused:

| Way out | Under a held turn |
|---|---|
| `tell_thread`, a thread's `reply` answer | sent, carrying the turn's level (exempt from the tool list, as today) |
| `ask_chat` | sent; the chat's turn is held to it |
| `answer_thread` (the chat answering a thread's question) | sent, carrying the level, only to the thread whose question this turn answers |
| `message_bot` | sent; the request carries the level for the recipient's turn only. Within this computer it holds that turn, not the conversation (unlike another computer's, which holds every later turn there) |
| The task's report (the turn's last message, when the task ends) | carries the level: the chat's report turn is held to it, as a conversation's reply already carries its ceiling (`conversation::carry`) |
| A routine run's result | posted as the routine's message, no turn: nothing to hold |
| `add_task`, `edit_memory`, routines, follow-ups, dev servers, skills, the bot's profile, `manage` | refused, as under every ceiling (`UNDER_CEILING`) |

`UNDER_CEILING` (`chat/team/ceilings.rs`) gains `ask_chat`, `message_bot` and `answer_thread` for a turn held
by its thread's own level (an app's thread) or by a message's. A turn held by its conversation (another computer's
network rule, app X ⇄ bot B) keeps today's list, so what is asked there stops there. The refusal text (`Ceilings::check_tool`) and the prompt's caution
(`team::caution`, "a computer the user trusts less") also name an outside app.

### Asking the bot's chat (decided)

- `ask_chat::put` lets the threads the user opened and an app started ask too, not only the chat's own tasks
  (`Source::own` in place of `is_bot`). A routine's run, a plan thread and a thread without a bot are unchanged.
- The question is a turn of the chat (`Queued::TaskAnswer`), which gains the question's level: an app's thread's
  question holds that turn to `min(X's level, the chat's mode)`.
- The prompt (`prompts::question`) says whose thread it is: one the chat handed out, one the user started (the chat
  doesn't see those otherwise), or app X's thread, whose words are framed as X's (`<outside_app>`).
- `answer_thread` (`ask_chat::route`, `tools::the_bots`) answers any thread's **open** question. Telling a thread the
  user or an app started anything else, and `forUser`, stay refused.
- The chat may answer from its own session, the user's private chat with it included (decided). Only for app X's
  threads on that bot; a bot's conversation with X below Allow (`message_bot`) still never starts as a copy of the chat.

### Messaging another bot from a thread (decided)

- **This computer's threads**: `work::acting_as` lets every thread of a bot act as its bot for `message_bot`, not only
  a routine's run. The thread then needs the `team` server, which a thread on the bot's own work or the user's doesn't
  get today (`session.rs`, `bots_own`): it gets that server with `message_bot` and `list_bots` only. What a run does
  today generalizes: the request keeps the thread's task (`Record::run` becomes `Record::thread`), the thread waits for
  the answer as for `ask_chat` (`run_reply::waits`), the answer reaches it as a message and reopens it once it ended
  (`run_reply` becomes `thread_reply`). The time limit and the brake on rounds stay as for a run.
- **One conversation**: every thread of A asking B uses the one A ⇄ B conversation (decided). B answers one request
  at a time, as it does today; each request names the thread that asked (`Record::thread`, in B's prompt and in the
  link rows).
- **When**: the threads' instructions (`work::BRIEF`) say a thread messages another bot only when it needs that bot's
  knowledge or information to go on, never for progress or as an FYI (decided: a prompt rule, no host check).
- **App X's thread**: its `message_bot` goes the way of the app's own `message_bot` (`assistant::message`): X is the
  sender, X's row for bot B decides (decided), and the conversation is X ⇄ B, X's own with B, never A ⇄ B. That keeps
  X's words out of the conversation between your two bots, and keeps today's rules for a
  conversation with X: below Allow it never starts as a copy of B's chat, and every turn there stays held to X's level. The answer goes to the thread instead of X's mailbox (`Back::Assistant` gains the
  thread). Today an app's thread below Allow has neither the `team` server nor a grant for it (`app_server`,
  `sandbox::Grant::allows`); both widen to `message_bot` and `list_bots` only, with the call checked again as X on the
  host.

### Who sees whom

- `work_status` lists, for a thread of this computer, every working thread of its bot, an app's included. For an app's
  thread, it lists that app's threads on the bot, and this computer's only when the app has the `allThreads` scope,
  which already lets the app itself see them (`threads::sees`): a title is the user's words. The scope limits what is
  listed, not what is delivered: a message to a thread whose id X has (it wrote to X's thread first) goes
  through. Another app's threads are listed only once a rule lets them through ([open decision 4](#open-decisions)).
- The overlap notice follows the same lines: the later-started thread is told, as at one level today. When
  that one is an app's thread that may not list the other, the notice goes to the other instead; between two apps that
  may not list each other, neither is told and whoever merges second resolves it.

### App-to-app rules (decided; the details proposed)

- **The row**: `app:X → app:Y` in the access rules, one direction per row. No row: a card. A row at Deny: refused
  without a card. What a row allows: [open decision 2](#open-decisions).
- **Where it applies**: X's thread to Y's thread (`tell_thread`, `reply` answers), and X's own `thread_send` to Y's
  thread through its `allThreads` scope.
- **The card** is an approval card in the bot's chat, from the receiving thread: the sender and its level, the
  receiving thread, the message quoted. It is never a choice card, which an app could answer itself (`thread_pending`,
  `tasks/update`), and it is never answered through MCP. **This time** delivers that message. **Always** delivers it
  and has the host write the row (the clients' `setAccessRules` stays loopback only). **Decline** refuses it.
- **While the card waits**, X's call returns at once with `needs_card`, and a second message from X to Y is refused
  with `needs_card` too. A host restart ends the card and X hears that nothing was sent.
- Clients show the rows in the app group of **Who may do what here**, beside the app → bot rows, to change or delete.

### Agents that can't hold the ceiling

- An agent with no mode careful enough fails the turn today (`sync_mode_under`), and a thread's failed start ends its
  task (`start_failed` → `end_task`). A message must never fail the recipient's task. So the host checks before it
  delivers (`Modes::under` on the agent's known modes) and refuses with `cant_hold`. Found only at the turn's start (a
  fallback agent, modes not read yet), the message fails, the sender hears so, and the recipient's task goes on.
- **Fallback agents**: the ceiling comes from the stamped levels, so a fallback step runs under it or is skipped
  (`ModeMissing`), as today. A turn held to Auto on an agent without Auto runs at Ask, with today's notice.
- **Turbo**: Antigravity's launch flag can't be lowered, so a held turn on it restarts its process first
  (`enforce_turn_turbo_boundary`), as for a network ceiling today.

### Host restart

- A turn under a ceiling isn't resumed today: the ceiling lived in memory (`Actor::resumes`). With the level on the
  entries, the running mark (`Inflight`) keeps the turn's ceiling, and the turn resumes under it. A thread's turn that
  was handling X's message is resumed held, not ended as lost.
- A waiting message fails at restart, as in a chat; its sender hears so, as a request's sender does.
- An open app-to-app card ends (above).

## What stays open

- **X's words stay in the session** (decided, known): only the turn that handles X's message is held; what X said
  stays in the thread's or chat's session, and a later turn in Bypass can act on it. Give a thread that talks to an
  app at a low level a careful mode of its own, or end it and start another.
- **X may read the user's private chat** (decided): the chat answering X's thread answers from its session, the
  user's private chat with that bot included. An app gets only what the chat says in its answer, at X's level.
- **Auto rests on the agent's auto mode** where the receiving turn isn't sandboxed ([open decision 1](#open-decisions)):
  this computer's threads and chats don't run in the sandbox.
- **A careful bot asking a free one** (one domain): a bot in an asking mode that reads untrusted text can still be
  told by that text to `message_bot` a bot in Bypass, which acts without asking. Give a bot that reads untrusted
  content a careful mode and no peers in Bypass, or keep it in a group the user reads.

## The sandbox

Stage 0 is built: #1036 (merged 2026-12-14) runs an outside app's threads below Allow in the OS sandbox, with a token
scoped to the thread; where the sandbox can't run, an Auto thread's turns run at Ask. That plan's principle, outside text sandboxed at every
level, doesn't reach this computer's threads and chats, which run outside the sandbox: a message from an app, at Allow
too, is held there by its level only. The rest of the sandbox plan is
[sandbox for outside sources](external-sandbox.md). Whether these stages wait for it is
[open decision 6](#open-decisions).

## UI

An HTML design comes before any UI code; this lists what it must show.

- **Who said it**: a message from another party in a thread's transcript names its source and level ("App X · Ask",
  "Thread "Fix login""): desktop `WorkThreadTranscript.tsx` (`ToldQuote`), iOS `ThreadChatView.swift` (`ToldFold`),
  Android `ThreadChat.kt` (`ThreadMessage`), TUI `tui/view/thread.rs`. This computer's own words keep today's look,
  without a level.
- **A held turn**: the turn shows its ceiling while it runs ("Held to Ask: App X's message"), where the clients show a
  turn's status, and its cards say so.
- **A thread's question in the chat**: the chat's turn names the thread that asked, and whose it is (yours, the bot's,
  app X's).
- **The app-to-app card** (This time, Always, Decline) on every client, TUI `y` / `a` / `n`. The rows in the access
  rules sheet: desktop `AccessRulesCard`, `AccessRuleSheet`; TUI MCP access sheet; iPhone and Android `NetworkSheet`
  (read-only).
- **Requests from threads**: the conversation's link row names the thread ("· ↪ thread "Fix login"").
- Website mockups that show a thread or the access rules (`web/app/components/`) change with the clients.

## Analytics

Feature use only, never content:

- `cross_domain_message`: `from`, `to` (`local`, `app`, `session`, `cloud`), `via` (`tell`, `ask_chat`, `request`,
  `answer`, `thread_send`), `level`, `outcome` (`sent`, `carded`, `once`, `always`, `declined`, `refused`,
  `cant_hold`).
- `turn_finished` gains `ceilingFrom: message` beside its `ceiling`; `message_steered` gains `held` for a message that
  waited rather than join a freer turn.
- `thread_messaged` loses `above` and `one_way`, gains `needs_card` and `cant_hold`; `chat_asked` gains `from` (`bot`,
  `user`, `app`); `run_replied` becomes `thread_replied` with the thread's `source`.
- `access_rules_changed` counts app → app rows; `app_rule_card` (`outcome`: `once`, `always`, `declined`, `expired`).
- Failure events for the Bug fixes dashboard where a stage replaces a check (`above`, `one_way`, `not_handed_out`).

## Tests

- Unit: a message carries the lower of its domain level and its turn's carried level; `hold_to_ceiling` with stamped
  levels, a fallback step after it; the queue batches only equal levels; a lower message neither joins nor stops a
  freer turn, an equal or higher one joins; `UNDER_CEILING` lets the three messaging tools through for a message's
  ceiling, not a network rule's; `answer_thread` only to an open question; `Inflight` resumes a held turn held.
- Host e2e (`host/tests/work_e2e.rs`, `team_e2e.rs`, `mcp_access_e2e.rs`, scripted agents): your thread's `ask_chat`
  and `message_bot` answers return to it; two threads' requests in one conversation, answered in turn; app X at Ask
  messages a Bypass thread, whose turn asks a card and whose next turn doesn't; X's thread's `ask_chat` holds the
  chat's turn and the chat is free after it; X's thread messages bot B under its row for B; an agent without a careful
  mode refuses the message and the thread goes on; a restart mid-held-turn resumes it held.
- App-to-app: the card, This time, Always (a row written), Decline, Deny without a card, a restart ending the card.
- Clients: Playwright (desktop) and Maestro (phones) for the source chip, the held turn and the card; TUI snapshot.

## Stages

0. **Sandbox for app threads**: built (#1036).
1. **Levels on messages** (host): stamp levels, the turn's ceiling from them, the queue and steering rules, the
   restart mark; `StartedBy` tells sessions apart (open decision 5); `above` and `one_way` give way to `min`, between this computer's threads and app threads both ways.
   Minor; `hello.messageLevels`.
2. **This computer's threads ask**: `ask_chat` from the user's threads, `answer_thread` to them, `message_bot` from every
   thread with `thread_reply`, one conversation per pair with each request naming its thread, the prompt rule.
3. **Apps**: X's messages delivered under `min` (`thread_send`, `tell_thread`), X's `ask_chat`, X's thread's
   `message_bot` (its `team` server and grant), `work_status` by scope, the analytics.
4. **App-to-app rules**: the rows, the card, the access rules sheet.
5. **Clients and docs**: the chip, the held turn, the card on iOS, Android, desktop and the TUI; website mockups;
   [permissions](../architecture/permissions.md), [work](../features/work.md), [bot collaboration](../features/bot-collaboration.md),
   [MCP access](../features/mcp-access.md), [thread communication](../design/thread-communication.md) and the user
   manual (`web/content/docs/`). Each stage's built part moves to `docs/features/` as it lands.

A new card kind is additive: no `minApp` raise ([compatibility](../reference/compatibility.md)); older clients need
to show it as an approval they can answer, which stage 4 checks on each.

## Why this model

Six ways were weighed on 2026-12-15 for threads and bots of different levels: (a) today's rules, (b) the lower of two
levels, (c) a card for every message going up, (d) words only going up, (e) a per-pair allow list, (f) no checks on
this computer and checks only for outside parties. The owner chose (f), in domains: on this computer every party is
the user's, so a check there only costs. On 2026-12-17 the owner made the rule between domains (b), as one rule for
everything: a message is never refused for its level, the turn that handles it is held to the lower one. That drops
the old plan's card for an outside app below Allow and its per-pair approval, and lets answers go back to a thread
that asked.

## Open decisions

The owner decided the rules above on 2026-12-17. These remain; recommended answers in bold.

1. **Auto into a turn that isn't sandboxed.** Today an app's thread runs at Auto only inside the OS sandbox, else at
   Ask (`work::ceiling_of`). This computer's working threads and chats never run in it, so `min` makes X's message at Auto run
   at Auto outside the sandbox. Options: (a) Auto as decided; (b) **Ask until [sandbox for outside sources](external-sandbox.md)
   covers such turns**, as the app's own threads do today; (c) refuse until then.
2. **What an app → app row allows.** (a) **Through or not (Allow or Deny, as a row to a session's mailbox); the turn
   runs at `min` of X's own row for the bot and Y's level**; (b) a level per row, a third input to `min`.
3. **Answers between two apps.** A row is one direction. Does Y's answer to X's `reply` question go back without a
   row Y → X? (a) **Yes, one answer to each question X asked**; anything else from Y needs its own row; (b) no, a
   second card.
4. **Seeing another app's threads.** Nothing lists them until a rule exists, so X's thread rarely has an id to raise
   the first card with. (a) **List them to an app's thread with `allThreads`, by id and app name, no title**; (b) list
   nothing; the user passes the id on.
5. **Sessions and cloud assistants**: each its own domain, under the rules for apps? **Yes.**
6. **Order with the sandbox plan**: wait for [sandbox for outside sources](external-sandbox.md), or ship on its own?
   **On its own**, with decision 1's (b).
