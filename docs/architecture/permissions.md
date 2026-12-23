# Permissions

The one overview of who may make a bot do what, and at which level it runs. Other pages link here instead of
restating it: [MCP access](../features/mcp-access.md) (the apps and their tools), [work](../features/work.md)
(threads), [bot collaboration](../features/bot-collaboration.md) (`send_message` to `bot:<id>`) and
[codync-network](../features/codync-network.md#ceilings-auto-and-ask) (other computers' rules).

Two things are kept apart throughout:

- **The agent's mode** (`BotConfig::mode`: Bypass permissions, Auto, the agent's default...): what the agent itself
  asks the user before it acts. The user picks it per bot, per thread setting or per thread.
- **The ceiling** (`codync_network::Access`, `Ceilings`): a cap the host puts on one turn because the text it works
  on comes from someone trusted less than the user. Under a ceiling the agent's mode is no freer than it, nothing is
  approved for it, and it calls only the host tools that read or answer the user.

A third thing sits under both: **the OS sandbox** ([Codync sandbox](../features/codync-sandbox.md), `host/src/sandbox/`),
which holds what the agent's processes can touch on the computer, whatever its mode or ceiling allow. Today it holds
plan threads and `/side` questions (`Profile::PlanReadOnly`, `SideReadOnly`: nothing of the user's writable, Codync's
data folder, credentials and shell rc files hidden) and outside apps' threads below Allow (`Profile::AppThread`,
[below](#a-threads-level)). Inside it the agent's Codync MCP servers call the host with a token of their own
(`sandbox::token_for`), bound to that thread and allowed only `chatCall`, `memoryCall`, `computerCall`,
`computerTools` and `awaitAction` as that thread (`api::http::scoped`), so the agent can't change a bot or act as another one through
them. A bot runs in it where its user turned that on ([a bot's Sandbox setting](../features/codync-sandbox.md#a-bots-sandbox-setting), off by default).

**A level is how far the user trusts one source (an app, a session, a cloud assistant, another computer, or this
computer itself) on one bot; it belongs to who asked, not to the agent.** It does two jobs:

1. **A ceiling** (`Level::ceiling`): a turn that source starts runs at the stricter of that ceiling and the agent's
   mode. The mode is lowered to one no freer than the ceiling, never raised (`codync_agent::modes::Modes::under`).
2. **A gate**: which threads the source may act on (`access::within`, `threads::resolve_to_act`) and which threads a
   thread may message (`peer::check_target`, [below](#who-talks-to-whom)).

| | Level | Mode |
|---|---|---|
| Belongs to | who asked (a source, per bot) | the agent's session (a bot, thread setting or thread) |
| Set by | the user, in the computer's access rules; the user's own work is Allow | the user, per bot, per thread setting or per thread |
| Decides | the ceiling of that source's turns, and what it may act on or message | what the agent asks the user before it acts |
| Example | app X is at Ask on bot A | bot A runs in Bypass permissions |

In that example a thread app X starts on bot A runs at Ask: every request is a card, though the bot's chat asks
nothing. The other way round, the user starts two threads on one bot, one in Bypass permissions and one in the
agent's ask-first mode: neither came from an app, so both are Allow (`work::external::level_of`), take no ceiling and
can `send_message` to `thread:<taskId>` each other both ways. The ask-first thread still shows an approval card before it
acts, because its own mode asks.

## Levels

`deny < read < ask < auto < allow` (`crate::access::Level`). As a ceiling (`Level::ceiling`,
`host/src/chat/team/control/access.rs`):

| Level | Ceiling | The turn |
|---|---|---|
| Deny, Read | (no turn: nothing to run) | — |
| Ask | `Access::Ask` | every request the agent makes is an approval card; host tools: only [those that read or answer](#host-tools-under-a-ceiling) |
| Auto | `Access::Auto` | the agent's own auto mode, anything it asks is a card; host tools: the same short list. An app's thread gets it only inside the OS sandbox (next section) |
| Allow | none | the bot's mode (or the one the call picked); every host tool |

## Outside sources

An outside source is an MCP app with a token, a session on this computer without one, a cloud assistant, or another
computer over [codync-network](../features/codync-network.md). Each call acts at

`min(the source's row for the bot it touches, the call's accessLimit)`

- The row comes from the computer's [access rules](../features/codync-network.md#access-rules), per bot
  (`Principal::level_in`, `clients.rs`); a call touching no bot uses the rows naming any agent
  (`Principal::level_anywhere`). `Caller::ceiling_in` (`control/mod.rs`) takes the lower of that and the level the
  call was admitted at.
- `accessLimit` (`control/mod.rs`, `level_arg(args, "accessLimit")`) can only narrow a call, never widen it.
- An action on an existing thread other than `send_message` passes `access::within(thread level, caller level)`
  (`threads::resolve_to_act`): a thread above the caller is refused `mode_escalation_denied`. `send_message` to
  `thread:<taskId>` goes under `min(caller level, recipient mode)` instead: into a thread the caller started, stamped with
  its identity and level; any other answers from a side session held to it, and its own turns are untouched
  ([who answers](../features/conversations.md#an-outside-party-and-a-thread)).

## A thread's level

Every thread works at one level (`work::external::level_of`). It is the cap for what may act on it and for whom it
may message, and it is the same as the ceiling its turns run under (`work::access_of`, set at the start of each of
its turns in `Actor::begin_task_source`, `agent/bot/turn.rs`). The level is kept on its task (`Task::started_by`),
so a host restart doesn't widen it.

| The thread was started by | Its level | Its turns run under |
|---|---|---|
| An outside app (`thread_launch`) | the level the call acted at (`StartedBy::level`) | that level's ceiling: Ask, Auto (Ask where the OS sandbox can't hold its agent, unless the user turned the bot's isolation off) or none at Allow |
| The user, in a mode they picked or in the agent's default mode | Allow | no ceiling; its agent's mode decides what it asks |
| The bot's chat (`add_task`) | Allow | no ceiling; the bot's thread mode |
| A routine's run | Allow | no ceiling; it acts as the bot (`routines`, `team`) |

An outside app's thread below Allow runs in the OS sandbox (`sandbox::Profile::AppThread`, details in
[MCP access](../features/mcp-access.md#levels)): only its folder writable, Codync's data folder hidden, and its Codync
servers reach the host with a token bound to it (`sandbox::Grant`, kind `app`) that the host takes only for those
servers' methods and always as that thread. So whatever its agent runs, it reaches the host only as that thread, under
its ceiling. Where the sandbox can't hold it, an Auto thread's turns run at Ask (`work::ceiling_of`), where every
command waits for the user. The user can turn this isolation off for a bot (on by default,
[a bot's Sandbox setting](../features/codync-sandbox.md#a-bots-sandbox-setting)): its app threads then run outside the
sandbox at their level, Auto included, still with their own token and servers.

A thread that isn't an outside app's has no own ceiling, whatever its agent's mode, so its own turns run at Allow; a
message from an outside app or a held thread into it holds only the turn that handles that message (`Hold`,
`work::level`).

## Message levels

Every cross-domain message (`send_message` to `thread:<taskId>`, an outside app's included) and every report or answer leaving a held turn stamps its
sender's level on the message (`data.level`, `work::level::stamp`). When the recipient's actor starts a turn:

- `Actor::hold_turn` (`agent/bot/turn.rs`) is the one place that works out what holds it: what it was queued with
  (`turn_carried`), the room lines its prompt shows (`active_group`), the conversation's rules now (`side_hold`) and a
  thread's own ceiling. It runs as the turn starts and again once its session is live and its prompt settled, before the
  session takes a mode (`Actor::settle_session`): a session that had to start new reads older lines again, which may
  hold the turn further. A new way for words to reach a turn sets one of those parts, never `Ceilings::hold` itself;
  [what a turn reads](#what-a-turn-reads) lists them all.
- Its ceiling (`Ceilings::hold`) combines the thread's own ceiling (`own`) and the strictest stamped level of the
  messages in that turn (`carried`) via `min(sender level, recipient mode)`. Once that turn ends, the thread's own
  ceiling (or none) comes back.
- This computer's own row of the [access rules](../features/codync-network.md#access-rules) (`rowLevel` on the message,
  `Hold::row`) joins that `min` for `send_message` to `thread:<taskId>`, `send_message` to `coordinator`, `send_message` to `bot:<id>` and their answers between the user's own
  bots and threads. It holds only the turn that handles the message: the reports and answers that turn sends don't carry
  it, unlike an outside source's level. A restart takes the stricter of the stored level and the row as it is now.
  A chat's `send_message` to `bot:<id>` is refused at send when the sender's own agent has no mode that can hold the answer to the row.
  That no answer comes (a failure, a stop) is the host's own word and isn't held to it, so the sender always hears it;
  a reason that may quote the recipient's agent is left out then, and stays in the conversation (`team::under_row`).
- In a group the user made, a turn reads the room's words only as far as its hold covers them: what a held turn says
  there carries its hold (`data.level`, `Actor::add`), and a freer turn reads that such a message is there, never its
  words (`group::covers`), which wait for a turn held as strictly. A [conversation](../features/conversations.md)'s side
  session reads every word of the [round](../features/conversations.md#rounds) it is in: each turn of it is held to the
  level the rules give the other side, read again at each turn (`conversation::level`, `Actor::side_hold`), to the
  strictest level on the messages that turn reads or quotes there (`group::raised`), the user's own turn too, and to the
  strictest that anything said or read in the round was held to before (`Round::level`), which ends with the round.
  Words and [records](../features/conversations.md#what-a-fork-reads) of earlier rounds it reads as in a group, only as
  far as its hold covers them. This computer's own row holds each of its turns again, so what a turn says there carries
  every level but the row.
- An answer with `replyTo` in the matching conversation goes back at the level of the turn that gave it, a thread's as much as the side
  session's (`Ceilings::answers_at`), and keeps that level on its message in the conversation.
- Work a turn leaves running in the background holds the turn its agent later begins about it as that turn was held
  (`inflight::background_hold`), whatever ran in between and after a host restart.
- A conversation is with one party: two clients of a cloud assistant behind one computer's address, or one address in
  two networks, get a conversation each (`conversation::same_party`), so one's level is never read for the other.
- Queued messages, reports and answers batch only when their holds match; a stricter message never joins or interrupts a
  freer running turn (`steer`: `Steer::Held`) and instead waits for its own held turn.
- Before delivering a message that requires a ceiling, the host checks that the recipient's agent has a mode that can
  hold it (`Ceilings::can_hold`, refusing `cant_hold` when it does not); if discovered at turn start, the message fails
  and the recipient's task keeps working.
- A held turn's permission cards strip `allow_always` (`updates::hold_permission_card`) so approving one request never
  widens later turns.
- A [`/side` question](../features/marketplace.md#commands) runs beside the turns of a bot's own chat, in the mode that
  chat would work in (the same choice, `agent/bot/modes/pick.rs`). The chat is
  [never held](../features/conversations.md#the-private-chat-is-never-held), so the question isn't either. As a guard, a
  ceiling on the chat would hold it the same (its mode, and cards without `allow_always`), and a stricter one that comes
  while it runs stops it (`Ceilings::stricter_than`), so it is never freer than the chat.
- A host restart (`Inflight::hold`, `adopt::restore_turn`) preserves a held turn's ceiling across restart and shim
  adoption. A turn on a message between the user's own bots and threads is marked so at Allow too
  (`Inflight::own_row`), and resumes under the row as it is now when that is stricter (`Inflight::under_row_now`); its
  kept agent, still in the freer mode, is stopped rather than taken over (`row_lowered`).

### What a turn reads

Every way another party's words reach a turn, and what holds the turn for them:

| The words | Their level | Where it joins the turn |
|---|---|---|
| Messages in a thread, batched or after a restart | `data.level` on each | `entries_hold` → `turn_carried` |
| A message steered into a running turn | `data.level` | `join_hold`; a stricter one waits for a turn of its own |
| Replies, reports, answers to a question | the turn that gave them (`answers_at`) | `turn_carried`, one level a batch |
| A conversation's lines of the open round, and what they quote | the level on each, the round's so far, the rules now | `rounds::ready` (`group::raised`) → `active_group`; `side_hold` |
| A conversation's earlier lines, and the records of its rounds | the level on each | not read when stricter (`rounds::opening`, `group::covers`) |
| The same lines read again by a new session (a lost session, a fallback agent) | as above | `settle_session` |
| A group's lines | the level on each | not read when stricter (`group::covers`) |
| A turn resumed or taken over by the next host | `Inflight::hold`, stopped and resumed instead when its row is lower now (`row_lowered`); a conversation's turn: its round's level and the rules now | `turn_carried`, held by `begin_task_source`; `restore_side` |
| A turn the agent begins itself | `background_hold`, and the turn before it | `turn_carried` |
| A recap for another agent | none needed: only what an agent here already heard (`main_messages`) | – |
| A compaction's summary | none needed: the same session's words | – |
| A conversation's conclusion in its home, a bot's chat or a thread (an answer the chat asked for, in its own words, among them) | the strictest of the turns that said it and the rules now (`Conclusion::level`) | none: [framed, not held](../features/conversations.md#below-allow-framed-not-held) |

## Host tools under a ceiling

A turn under a ceiling calls only the host tools in `UNDER_CEILING` (`host/src/chat/team/ceilings.rs`):
`send_message`, `send_file`, `request_decision`, `react`, `publish_artifact`, and tools that only read (`list_*`,
`work_status`, `recall_task`, `read_progress`, `search_memory`, `search_history`, `read_memory`), and the messaging tools
`send_message` to `coordinator` and `send_message` to `bot:<id>`: their own rules check them, and they carry the turn's level on (it
holds the [round](../features/conversations.md#the-one-rule) the words join or open). `send_message` to `bot:<id>` then reaches only this computer's bots,
since a letter to another computer carries no level yet. Every other tool (`edit_memory`, routines, follow-ups, dev servers, the bot's profile, skills or fallbacks) is
refused, and so is any tool added later until it is listed. The check runs on every bot tool call
(`api::bots::call`, `Ceilings::check_tool`). A thread's own `send_message` to `thread:<taskId>` and `work_status` carry the sender's level
rather than being blocked by `Ceilings::check_tool`.

## Who talks to whom

Under [trust domains](../plans/trust-domains.md) a message carries its source's level, and the turn that handles it is
held to `min(source level, recipient mode)`. Message levels (`send_message` to `thread:<taskId>`, an outside app's included), and `send_message` to `coordinator` and
`send_message` to `bot:<id>` from threads are built, and so are the rows between two outside apps.

Between threads of one bot (`work::peer`, [details](../features/work.md#who-talks-to-whom)):

- Every working thread of a bot can message every other working thread of that bot (`send_message` to `thread:<taskId>`). The message opens
  (or continues) the two threads' conversation: the recipient answers from a side session forked from its own session,
  whose turn runs at `min(sender level, recipient mode)`; the recipient thread itself is never held by it. The answer
  comes back to the sender at that level, and what the side session hands on goes home to the recipient thread as
  words of its own once the round is over.
- Between two outside apps' threads the user may add an [access rule](../features/codync-network.md#access-rules)
  `app:X → app:Y`: it joins the `min`, and at Read or Deny closes that direction, answers included (`app_rule`). It
  holds the app's own `send_message` there too. A pair without one goes by the Any app → Any app row, Allow unless
  changed: the message goes through, and no card asks about it.
- An outside app's thread only lists other threads in `work_status` when its app has the `allThreads` scope, and sees
  other apps' threads by id and app label only (never their titles).

A thread and its bot's chat:

- **`send_message` to `coordinator`** (a thread asks its chat) works for a task the chat handed out and a thread an outside app
  started (`ask_chat::may_ask`; a routine's run, a plan thread and a thread without a bot are refused,
  `not_handed_out`). The question carries the stricter of what the app's rule lets it do with that bot now and what
  its turn is held to (`ask_chat::level`). It goes to the bot's side session in their conversation, a fork of the
  chat, whose turn runs at `min` of that and its own mode; the bot's own chat is never held. An app's rule at Read or
  Deny, or an app no longer let in there, refuses it (`denied`), and so does a bot whose agent can't be held to it
  (`cant_hold`).
- **The answer** is the side session's reply, which goes to the thread at the question's level. An app gets what the
  side session says, which may come from the user's private chat with that bot (it is a fork of it,
  [conversations](../features/conversations.md#who-talks-from-where)). There is no `answer_thread`: the chat can't
  answer or tell a thread the user or an app started anything else (`users`).
- **Reports**: what an outside app's or the user's thread comes to is reported nowhere: it never becomes a turn of
  the chat (`work::deliver`). What the side session submitted on an app's thread's question does, as a
  [conclusion](../features/conversations.md#conclusions) framed at that level. A routine's run reports to the routine; the chat's own tasks report to the chat.
- **The chat acting for a thread**: the bot's side session takes a turn for its own tasks' reports and for threads'
  questions; one from a held turn holds that side session's turn to the same level, never the chat's.
- **What the clients show**: a message whose turn really runs in a more careful mode for it says so (`data.held`:
  `ask` or `auto`, the level it runs at, `Actor::lowered_to`); none where the recipient was as careful already.

Bots and other bots (`send_message` to `bot:<id>`, [bot collaboration](../features/bot-collaboration.md#how-a-message-runs)):

- From a bot's chat on this computer: the recipient works in its own conversation chat with its own folder, tools,
  memory and mode. No ceiling but this computer's own row ([message levels](#message-levels)), Allow unless the user
  changed it: both are the user's bots, and the sender's own turn ran at Allow.
- From a thread on the bot's work, the user's or a routine's (not a plan thread): it asks as its bot
  (`work::acting_as`), in the two bots' one conversation, and the request names the thread. A request from a held turn
  holds the recipient's turn to the same level. The answer goes back to that thread alone (`work::thread_reply`), whose
  turn on it is held to the level it came with: the recipient's turn's, or the network rule's for another computer's.
- From an outside app's thread: it asks as the app, never as the bot it runs on. The app's rule for **the bot asked**
  decides (`work::level::on_other_bot`), narrowed by what the app held its own call to (`accessLimit`, a lower
  `approval`: `StartedBy::limit`), which stays whatever the rules become; a bot the app wasn't given, Read and Deny
  are refused. The conversation is the app's own with that bot, its request's turn held to that level, and the answer comes back to the
  thread instead of the app's inbox. It reaches only bots on this computer, and their chats, never another bot's thread.
- From an outside app, session or cloud assistant: it needs Ask or more on that bot, and the recipient's turn runs
  under that row's level as its ceiling.
- From another computer: the recipient's turn runs under the stricter of what that request was asked with and the
  conversation's network rule (`agent/bot/queue.rs`, `crate::access::stricter`); a reply to this computer's bot runs
  under its rule too (`Queued::BotReply`).

## Who runs at which level

| The one asking | What it asks for | Runs at | Example |
|---|---|---|---|
| An app at Ask | `thread_launch` on a bot in Bypass permissions | Ask | the thread's every request is a card, though the bot's chat asks nothing |
| An app at Ask | `send_message` to `thread:<taskId>`, the bot's own thread | Ask, in the thread's side session; the thread's own turns run free | framed as outside app, cards offer no Always allow |
| An app at Allow | `thread_launch` with no mode | Allow, the bot's thread mode | a Bypass bot's thread asks nothing |
| An app at Allow, `accessLimit: ask` | `thread_launch` | Ask | the limit narrows the call |
| An app at Auto | `thread_launch` | Auto inside the OS sandbox; Ask where it can't run; Auto outside it on a bot whose user turned isolation off | its agent changes only its folder |
| An app's thread at Ask | `send_message` to `coordinator` to the Bypass bot's chat | Ask for that turn; the chat's next one runs free | the chat answers, its every request a card |
| A thread the user opened | `send_message` to `coordinator` | refused, direct replies stay in that thread |
| An app's thread at Ask | `send_message` to `thread:<taskId>` to the chat's own thread | sent; recipient's turn runs at Ask (`min`) | next turn on that thread runs free again |
| An app's thread at Ask | `send_message` to `thread:<taskId>` to another app's thread at Ask | sent; the other runs at Ask | same level, both ways |
| App X's thread | `send_message` to `thread:<taskId>` to app Y's, with a row X → Y at Read or Deny | refused (`app_rule`) | Y's to X still goes through |
| An app's thread at Ask | `edit_memory`, `start_dev_server` | refused (ceiling) | it says in its last message what it would do |
| An app's thread at Ask | `send_file`, `request_decision` | at Ask: shown to the user | the user decides on the card |
| The chat's own thread | `send_message` to `thread:<taskId>` to an app's thread at Ask | sent asynchronously | recipient runs at Ask, answer back holds the asker's turn to Ask |
| The chat's own thread | `send_message` to `coordinator` | the chat answers at its own mode | both run at Allow |
| A bot's chat on this computer | `send_message` to `bot:<id>` to another bot | the recipient's own mode | a Bypass recipient asks nothing |
| A thread the user opened | `send_message` to `bot:<id>` to another bot | the recipient's own mode | the answer comes back to that thread, not its bot's chat |
| An app's thread (Allow on its own bot) | `send_message` to `bot:<id>` to a bot the app has at Ask | Ask | the app's rule for the bot asked decides; the answer comes back at Ask |
| A session at Auto | `send_message` to a bot | Auto | the recipient's requests are cards |
| Another computer under an `ask` rule | a request to a bot | Ask | it can't call `send_message` from there |

## Recipient checks

The built-in [message router](../features/conversations.md#sending-a-message) resolves identity from the session.
A ceiling that permits answering still excludes task control. The host checks thread ownership before opening
a query fork or resuming work. A user-initiated turn in a thread cannot contact its coordinator or fall back to
the private chat. The question, answer and history-only conclusion use the same protected conversation read
path as other entries. Only the originating side receives its deliverable conclusion.

## Conversation submissions

The host checks the side identity, live turn, conversation membership and current direction before accepting `report_conclusion`. No recipient is accepted. As the round ends, the strictest of the side's current level and the submitting turns' levels applies.
