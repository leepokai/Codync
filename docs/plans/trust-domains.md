# Trust domains

**Status: being built** (what is built: [stages](#stages)). Who may talk to whom was decided by the owner on 2026-12-17; how the host does it is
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
`host/src/chat/work/{peer,external,ask_chat,thread_reply,tools,overlap,tell}.rs`,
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
| App X → app Y's thread | always, no card, unless an app-to-app row denies it | `min`, the row included when there is one | yes |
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
- **X at Auto.** As at Ask, but the turn runs in the agent's own auto mode, in the sandbox or not (decided).
- **An answer back.** "Fix login" (Allow) asks X's thread (Ask) with `reply`. Today that is refused (`one_way`). Now
  X's thread answers, and "Fix login" handles the answer in a turn held to Ask.
- **X asks the bot.** X's thread on Ann, at Ask, calls `ask_chat("Has the user picked a database?")`. Ann's chat
  answers it in a turn held to Ask, and may answer from what the user said in their own chat with Ann (decided, with
  the risk known: [what stays open](#what-stays-open)). After that turn Ann's chat works in its own mode again.
- **X asks another bot.** X's thread on Ann, at Ask, calls `message_bot(Bob, …)`. X's row for Bob is Allow: Bob works
  on it as it is set. Were X's row for Bob Read or Deny, the call would be refused, whatever X's row for Ann.
- **Two apps.** X's thread tells Y's thread something. No card: it is delivered, and Y's thread handles it at the lower
  of X's level for that bot and its own. The user wants X kept away from Y and adds the row `app:X → app:Y` at Deny: from
  then on it is refused. A row at Ask would let it through and hold the turn to Ask. The other direction, Y to X, has
  its own row, and X can't ask Y for a `reply` while Y → X is denied.

## Domains

A **trust domain** is a set of senders the host treats as one party: inside it nothing is checked.

| Domain | Members | Its level toward a bot here |
|---|---|---|
| **This computer** | the user, every bot's chat, group chats and two-bot conversations, threads the user, a bot or a routine started, routine runs | Allow |
| **One outside app** (per MCP client id, `app:<id>`) | its own calls and every thread it started (`Task::started_by.client`) | its row for that bot (`Principal::level_in`), narrowed by the call's `accessLimit` |
| **One coding agent session**, **one cloud assistant**, **one other computer** | as today | their rows and network rules, unchanged |

The 2026-12-17 decisions name outside apps. Sessions and cloud assistants start threads over the same MCP tools, so
this plan treats them as apps, each its own domain. That needs a key of its own per
session: `StartedBy` gains the sender's kind and a session's address, since `client` alone is `local` for every session
without a token, and "no check inside one app" would take them all for one. Another computer keeps its network
rules as they are, and since stage 6 its text holds only the turn that handles it, as an app's does
([below](#conversations-with-other-computers-only-the-turn)); the rule that the user's own chat is shared only
with computers at `allow` stays (that conversation never starts as a copy of the chat). Only an app's thread asking
its own bot's chat may get the chat's private content (decided).

## What changes in today's rules

| Today | Under this plan |
|---|---|
| A thread messages only threads at its level or below (`above`); down, it can't ask for an answer (`one_way`) | any thread of the bot, both ways; the recipient's turn is held to `min` |
| `ask_chat` only for a task the chat handed out (`not_handed_out`); not under a ceiling | also threads the user opened or an app started; under a ceiling it carries the level, and the chat's turn is held to it |
| `answer_thread` refuses a thread the user started (`users`) | it answers any thread's open question; telling such a thread anything else stays refused |
| `message_bot` from a thread only for a routine's run (`work::acting_as`, `work::thread_reply`) | from any thread; the answer goes back to that thread |
| An app's thread below Allow can't reach a thread without a ceiling, and an app's `thread_send` is refused above its level (`access::within`, `mode_escalation_denied`) | its message is delivered, held to `min`; `thread_steer`, `thread_interrupt` and answering cards keep `within` |
| Two apps' threads at the same level talk freely | they still talk, the turn held to `min`; an app-to-app row can lower or deny one direction |
| Overlap notice: the higher of two levels is told, the lower isn't | the later-started thread is told, always; an app's thread that may not see the other's title is told without it ([below](#who-sees-whom)) |
| A turn under a ceiling can't call `ask_chat`, `message_bot` or `answer_thread` (`UNDER_CEILING`) | an app's thread, and a turn held by a message's level, can; what it sends carries the level ([below](#what-a-held-turn-sends-on)). A turn held by words from elsewhere (`Hold::away`) still can't |
| Sessions without a token are one principal (`local`) | each session its own domain, keyed by its address (`Sender::Session`) |
| Network rules and letter ceilings | unchanged |
| A conversation with another computer, an app (X ⇄ bot B), a session or a cloud assistant holds every later turn there, the user's included (`conversation.ceiling.*`) | only the turn that handles that side's text is held; a restart resumes it held (stage 6) |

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
    as the app's own `message_bot` reads it (`Asker::level_on`), and, to another app's thread, the app-to-app row
    when there is one; and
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
(`team::caution`, "the user's access rules hold this turn to a lower level") names them all.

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
  the answer as for `ask_chat` (`thread_reply::waits`), the answer reaches it as a message and reopens it once it ended
  (`thread_reply`). The time limit and the brake on rounds stay as for a run.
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
  thread, it lists that app's threads on the bot, and the others only when the app has the `allThreads` scope, which
  already lets the app itself see them (`threads::sees`). Another app's threads are listed with their id and the app's
  name only, no title (decided). The scope limits what is listed, not what is delivered: a message to a thread whose id
  X has (it wrote to X's thread first) goes through.
- The overlap notice always goes to the later-started thread (decided). An app's thread that may not see the other's
  title gets the notice without it: the files and the other thread's id.

### App-to-app rows (decided)

- **No row: it goes through**, at the one rule's `min`. No card is ever raised for it.
- **A row `app:X → app:Y`** in the access rules, one direction each, takes the same levels as an app's row. It only
  makes things stricter: its level joins the `min`. At Read or Deny that direction is closed, answers included.
- **Where it applies**: X's thread to Y's thread (`tell_thread`, `reply` answers), and X's own `thread_send` to Y's
  thread through its `allThreads` scope.
- **`reply` is checked when asked**: X can't ask Y for an answer while Y → X is closed; it is refused at once, rather
  than leaving X's thread waiting for an answer that can't come.
- An `app:` target never matches a bot, and a row to a bot never matches an app.

### Agents that can't hold the ceiling

- A task keeps words passed on for a session that starts it again, and those have no level. So held words are never
  kept: a working thread only gets the message, and a held answer to a task set aside goes to its bot's chat.
- An agent with no mode careful enough fails the turn today (`sync_mode_under`), and a thread's failed start ends its
  task (`start_failed` → `end_task`). A message must never fail the recipient's task. So the host checks before it
  delivers (`Modes::under` on the agent's known modes) and refuses with `cant_hold`. Found only at the turn's start (a
  fallback agent, modes not read yet), the message fails, the sender hears so, and the recipient's task goes on.
- **Fallback agents**: the ceiling comes from the stamped levels, so a fallback step runs under it or is skipped
  (`ModeMissing`), as today. A turn held to Auto on an agent without Auto runs at Ask, with today's notice.
- **Turbo**: Antigravity's launch flag can't be lowered, so a held turn on it restarts its process first
  (`enforce_turn_turbo_boundary`), as for a network ceiling today.

### Conversations with other computers: only the turn

> To be superseded by [conversations](conversations.md) (decided, not built), which holds each side for the whole conversation instead of
> the turn. This section stays the current behavior until that plan is built.

**Decided** by the owner (2026-12-17, 「統一成只有那一輪，接著跑限制還在」): in a conversation with a bot on another
computer, an outside app (X ⇄ bot B), a session or a cloud assistant, only the turn that handles that side's text is
held, as for messages on this computer, and after a host restart it goes on, still held. Kept as they are (decided):
a turn held by such text can't `message_bot` (nor `ask_chat` or `answer_thread`), and the user's private chat reaches
only a computer the rules set to `allow`. How (built in stage 6):

- **The source is a fact on the message.** A request's record keeps its level and that it came from elsewhere
  (`Record::away`), and so does an answer from another computer (on the request it answers, which a restart relays
  from, `BotReply::entry`). `Hold::away` replaces `Hold::conversation`: it keeps the tools above refused and marks the
  text as another party's, but holds that turn alone. The running mark keeps it (`Inflight`'s `away`), so a turn that
  resumes (one reading an answer from elsewhere, a waiting answer relayed again) goes on held.
- **A request whose turn was running when the host restarted ends failed** (decided, 2026-12-18), on this computer
  and from elsewhere alike, never run again free; its sender decides whether to ask again. Stage 3 of the
  [host handoff](host-handoff-state.md) changes this: a new host picks the old agent's turn up, at the level kept on
  the message.
- **The private chat goes by the level last heard from elsewhere.** `conversation::limited` reads the newest request
  from elsewhere or answer from another computer in the conversation (its latest 200 lines): only one that came in at
  `allow` lets the session begin as a copy of the user's chat. A level that can't be read is limited, and so is
  another computer not heard from yet; two bots of this computer that heard nothing from elsewhere share it.
- **A level that can't be read is never Allow.** A record from elsewhere that keeps no level, or one this host doesn't
  know, is Ask; a level is always written for such a record, Allow included, so lost and Allow differ.
- **The kv rows go.** `conversation.ceiling.*` and every read of it (`ceiling`, `carry`, the turn's hold, restart,
  the bot's chat's news, forks) are deleted, with nothing kept for an old host's rows: the conversation's next turns
  are held by their own messages from the next start on.
- **A freer turn in the same room** reads that a held message is there, never its words (stage 6's first part, built:
  [message levels](../architecture/permissions.md#message-levels)).
- **Background work** a turn held this way left running: decided 2026-12-18 (「背景任務也應該算做那一輪的一部分」), it
  is part of that turn, runs to its end and stays held until then; built in the next stage
  ([only the turn's background work](#stages)).
- **Its words stay in the conversation's session** (decided, known): see [what stays open](#what-stays-open).

### Host restart

- A turn under a ceiling isn't resumed today: the ceiling lived in memory (`Actor::resumes`). With the level on the
  entries, the running mark (`Inflight`) keeps the turn's ceiling, and the turn resumes under it. A thread's turn that
  was handling X's message is resumed held, not ended as lost.
- A turn on a message between this computer's own threads and bots resumes at the stricter of its mark and this computer's
  own row as it is now.
- A waiting message goes to its thread or chat again, still at its level (`messages::hand_on_queued`). Only one whose
  thread no longer works on its task fails; the thread that sent it hears so (`peer::undelivered`), as it does when a
  Stop drops its message.

## What stays open

- **X's words stay in the session** (decided, known; for another computer, a session or a cloud assistant too, decided
  2026-12-18): only the turn that handles X's message is held; what X said stays in the thread's or chat's session
  (for another computer, the conversation's), and a later turn in Bypass can act on it. Give a thread that talks to an
  app at a low level a careful mode of its own, or end it and start another; set a computer other people can run code
  on to Ask or Deny, or give the bots it reaches a mode that asks first.
- **X may read the user's private chat** (decided): the chat answering X's thread answers from its session, the
  user's private chat with that bot included. An app gets only what the chat says in its answer, at X's level.
- **The receiving turn relies on its ceiling alone** (decided): a message at Auto runs at Auto in this computer's
  threads and chats, which aren't in the sandbox. Nothing but the agent's own auto mode and the tool list holds it
  there. An app's own thread still drops to Ask where its sandbox can't run (#1036).
- **A careful bot asking a free one** (one domain): a bot in an asking mode that reads untrusted text can still be
  told by that text to `message_bot` a bot in Bypass, which acts without asking. Give a bot that reads untrusted
  content a careful mode and no peers in Bypass, or keep it in a group the user reads.

## The sandbox

Stage 0 is built: #1036 (merged 2026-12-14) runs an outside app's threads below Allow in the OS sandbox, with a token
scoped to the thread; where the sandbox can't run, an Auto thread's turns run at Ask. That plan's principle, outside text sandboxed at every
level, doesn't reach this computer's threads and chats, which run outside the sandbox: a message from an app, at Allow
too, is held there by its level only. The rest of the sandbox plan is
[sandbox for outside sources](external-sandbox.md). These stages don't wait for it (decided). Since 2026-12-17 the
Codync sandbox is off by default for every bot and thread, outside sources included, and whether #1036 stays is
open ([decided 10, D9](codync-sandbox.md#decided)).

## UI

- **Who said it, a held turn, a thread's question in the chat**: **built** on every client:
  [whose words a thread got](../features/work.md#whose-words-a-thread-got). The source line names the party, never its
  level; the level shows only when the turn was lowered (`held`). A held turn's cards offer no "Always allow".
- **App-to-app rows** in the access rules sheet: desktop `AccessRulesCard`, `AccessRuleSheet`; TUI MCP access sheet;
  iPhone and Android `NetworkSheet` (read-only).
- **Requests from threads**: the conversation's link row names the thread ("· ↪ thread "Fix login"").
- Website mockups that show a thread or the access rules (`web/app/components/`) change with the clients.

### Fields the clients read

What the host sends for the screens above. All are additive: an older client ignores them, and a client on an older
host finds them missing.

| Stage | Where | Shape | Means |
|---|---|---|---|
| 1 | a user entry of a thread's transcript (`data`) | `fromThread: {taskId, title, titleHidden?, ended?, app?: {label, client, from}}` | another thread sent it; `app`: an outside app started that thread; `titleHidden`: `title` is a stand-in, not the thread's |
| 1 | the same | `mcp: {label, from, …}` | an outside app sent it itself (`thread_send`) |
| 1 | the same | `relay: true` (`ask: true`: it wants an answer) | from the bot's chat: what it passed on, or its answer to the thread's question |
| 1 | the same | `level`: `ask`, `auto`, `allow` | the level it came with; not for show by itself |
| 1 | the same | `held`: `ask` or `auto` | the turn that handled it really ran in a more careful mode because of it; missing when nothing was lowered |
| 2 | a notice in the bot's chat (`data`) | `threadAsk: {taskId, title, app?: {label}, status, held?}`, `status`: `queued`, `working`, `done`, `failed` | a question of a thread the user or an app started; none for a task the chat handed out |
| 3 | the request's entry in the two bots' conversation, and the bots' link rows (`data`) | `fromThread: {taskId, title, botId, app?, toChat?}` | the thread of bot `botId` that asked; never `titleHidden` |
| 3 | a message in the asking thread (`data`) | `botReply: true` | another bot's answer |
| 4 | `networkView` `accessRules`, the group of `kind: "app"` | a row `{from: "app:X", to: "app:Y", access, levels, label, toLabel, toKind: "app"}`; the group's `targets: [{id: "app:Y", label}]` | a rule between two apps, and the apps a new one can name |
| 4 | `setAccessRules {rows}` | `{from: "app:X", to: "app:Y", access}` among the whole table's rows | writes it: on the computer only, as every row; one app on each side, not the same one, never `*` |

### Default rules

**Built**, the host and every client ([access rules](../features/codync-network.md#access-rules)). Decided by the owner on 2026-12-17: the built-in defaults show in the access
rules, can be changed and put back; an app without a level of its own follows the Any app default, one with its own
stays; the default for other computers can be changed; so can this computer's own row, Allow by default. All fields are
additive.

| Where | Shape | Means |
|---|---|---|
| `networkView` `accessRules`: a default row (`cloud:* → *`, `session:* → *`, `app:* → app:*`, `app:* → *`) | `defaultLevel` beside `access` | always listed, last in its group; putting it back is `setAccessRules` with the row at `defaultLevel`. `default: true`: it is at it now |
| the same, `app:* → *` | `defaultLevel: "auto"`, `label: "Any app"` | what an app without a row gets; the English label is for clients that don't know `app:*` |
| the same, `app:* → app:*` | `defaultLevel: "allow"`, `label` and `toLabel` `"Any app"`, `toKind: "app"` | what a pair of apps without a row gets; `allow` is "as the sending app", holding nothing more |
| the same, `app:X → *` | `inherited: true` | the table has no such row: the host filled in what X inherits. New clients don't list it; older ones do |
| a group of `kind: "computer"` | `defaultAccess` (there today), `defaultLevel: "auto"`, `levels` | what a computer no row matches gets in that network; no `read` |
| a new group `{kind: "local"}` | `access`, `defaultLevel: "allow"`, `levels` (all five), `detail`, `rows: []` | this computer's own row. `detail`: English, what it covers and what it doesn't. No rows, since older clients send back every row they get |
| `setAccessRules {rows?, local?}` | `local`: a level | sets this computer's own row; either may be left out and stays as it was |
| `setNetworkRules {network, rules?, defaultAccess?}` | `defaultAccess`: `deny`, `ask`, `auto`, `allow` | sets the network's default; either may be left out and stays as it was. `networkView`'s `networks[].defaultAccess` follows |
| a message in a thread (`data`) | `rowLevel`: `ask`, `auto` | this computer's own row holds the turn that handles it; not for show by itself (`held` is) |

- **Deleting** an app's own row (`app:X → *`) makes it follow the default again.
- **A filled-in row is never saved.** A client sends the whole table back, so the host skips an `app:X → *` the table
  doesn't have whose level is what X inherited before the save; at any other level it is the user's. It goes by its own
  table, never by an `inherited` a client sends. Rows an older client wrote out already stay as they are: they can't be
  told from the user's own, and dropping one would widen that app once the default is raised. They show as rules, and
  deleting one makes the app follow the default.
- **This computer's own row** holds messages between its threads (`tell_thread`), from a thread to its bot's chat
  (`ask_chat`) and between its bots (`message_bot`), answers included, at `min(row, the recipient's own mode)`. Read and
  Deny refuse when sent. It holds only the turn that handles the message: that turn's reports and answers to its own
  chat don't carry it. Not covered: what the user writes, work a chat hands to its threads and tells them, a thread's
  report, `answer_thread`, group chats, and the host's own notices.
- **What can't be read is never wider**: a table, a network default or a local row the host can't read counts as Deny.
- `setAccessRules`, `setNetworkRules` and `mcpClientUpdate` are for this computer only (`devices::LOCAL_ONLY`): no
  phone, outside app or bot changes a level.

## Analytics

Feature use only, never content:

- `cross_domain_message`: `from`, `to` (`local`, `app`, `session`, `cloud`), `via` (`tell`, `ask_chat`, `message_bot`,
  `answer`, `thread_send`), `level`, `outcome` (`sent`, `refused`, `cant_hold`).
- `turn_finished` gains `ceilingFrom: message` beside its `ceiling`; `message_steered` gains `held` for a message that
  waited rather than join a freer turn.
- `thread_messaged` loses `above` and `one_way`, gains `app_rule` and `cant_hold`; `chat_asked` gains `from` (`bot`,
  `user`, `app`); `run_replied` gains the thread's `source` (`thread_replied` is already the event of `tell_thread`'s
  answers).
- `access_rules_changed` counts app → app rows.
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
- App-to-app, two clients on a real host: through without a row at `min`; a row at Ask holds the turn; Deny closes one
  direction and its answers; `reply` refused while the way back is closed.
- Clients: Playwright (desktop) and Maestro (phones) for the source chip, the held turn and the rows; TUI snapshot.

## Stages

0. **Sandbox for app threads**: built (#1036).
1. **Levels on messages** (host): **built.** Stamp levels, the turn's ceiling from them, the queue and steering rules,
   the restart mark, levels on reports and answers; `StartedBy` tells sessions apart; `above` and `one_way` give way to
   `min`; `thread_send` delivered under `min`; held permission cards drop `allow_always`; `work_status` scopes and
   title redaction; overlap notice notifies the later-started thread.
2. **Threads ask their bot's chat**: **built.** `ask_chat` from the user's threads and an app's, its level on the chat's
   turn, `answer_thread` to them, the question's row in the chat (`threadAsk`), `held` on a message and `titleHidden`.
3. **Threads ask other bots**: **built** ([asking another bot](../features/work.md#asking-another-bot)). `message_bot`
   from every thread but a plan thread, the answer back to the thread that asked (`thread_reply`), one conversation a
   pair with each request naming its thread (`data.fromThread`), the prompt rule. For an app's thread: its `team` server
   and grant, and the app's rule for the target bot. A network-held answer now reaches the thread at its level too,
   where it went to the chat before.
4. **App-to-app rows** (host): **built** ([access rules](../features/codync-network.md#access-rules)). The rows, their
   storage and API (`toKind`, `targets`); they hold the app's other calls on the other app's threads too
   (`thread_steer`, `thread_interrupt`, answering cards).
5. **Clients and docs**: **built** on iOS, Android, desktop and the TUI: the source line, the held turn, the question's
   row, the asking thread in the two bots' conversation and the rows in the access rules; left to go over:
   [permissions](../architecture/permissions.md), [work](../features/work.md), [bot collaboration](../features/bot-collaboration.md),
   [MCP access](../features/mcp-access.md), [thread communication](../design/thread-communication.md) and the user
   manual (`web/content/docs/`). Each stage's built part moves to `docs/features/` as it lands.

6. **Conversations with other computers hold only the turn**: the room's words a freer turn reads (built),
   [only the turn](#conversations-with-other-computers-only-the-turn) (built), then its background work (open).

## Why this model

Six ways were weighed on 2026-12-15 for threads and bots of different levels: (a) today's rules, (b) the lower of two
levels, (c) a card for every message going up, (d) words only going up, (e) a per-pair allow list, (f) no checks on
this computer and checks only for outside parties. The owner chose (f), in domains: on this computer every party is
the user's, so a check there only costs. On 2026-12-17 the owner made the rule between domains (b), as one rule for
everything: a message is never refused for its level, the turn that handles it is held to the lower one. That drops
the old plan's card for an outside app below Allow and its per-pair approval, and lets answers go back to a thread
that asked.

## Open decisions

None. The owner settled the last ones on 2026-12-17: Auto runs at Auto whether or not the receiving turn is sandboxed;
apps reach each other without a card, with an optional row per direction; sessions and cloud assistants are each their
own domain; these stages don't wait for the sandbox plan.
