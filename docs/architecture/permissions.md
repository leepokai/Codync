# Permissions

The one overview of who may make a bot do what, and at which level it runs. Other pages link here instead of
restating it: [MCP access](../features/mcp-access.md) (the apps and their tools), [work](../features/work.md)
(threads), [bot collaboration](../features/bot-collaboration.md) (`message_bot`) and
[codync-network](../features/codync-network.md#ceilings-auto-and-ask) (other computers' rules).

Two things are kept apart throughout:

- **The agent's mode** (`BotConfig::mode`: Bypass permissions, Auto, the agent's default...): what the agent itself
  asks the user before it acts. The user picks it per bot, per thread setting or per thread.
- **The ceiling** (`codync_network::Access`, `Ceilings`): a cap the host puts on one turn because the text it works
  on comes from someone trusted less than the user. Under a ceiling the agent's mode is no freer than it, nothing is
  approved for it, and it calls only the host tools that read or answer the user.

A third thing sits under both: **the OS sandbox** ([Codync sandbox](../plans/codync-sandbox.md), `host/src/sandbox/`),
which holds what the agent's processes can touch on the computer, whatever its mode or ceiling allow. Today it holds
plan threads only (`Profile::PlanReadOnly`): nothing of the user's writable, Codync's data folder, credentials and
shell rc files hidden. Inside it the agent's Codync MCP servers call the host with a token of their own
(`sandbox::token_for`), bound to that thread and allowed only `chatCall`, `memoryCall`, `computerCall` and
`computerTools` as that thread (`api::http::scoped`), so the agent can't change a bot or act as another one through
them. A per-bot sandbox comes with its setting (that page's part 3).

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
can `tell_thread` each other both ways, with `reply`. The ask-first thread still shows an approval card before it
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

## Remembered always-allows

An agent's `allow_always` answer lasts only for its ACP session, and each thread is a new session, so the same
command asked again in every thread. When the user picks an approval card's `allow_always` option for a shell
command, the host therefore also remembers that exact command line (whitespace-normalized) on the owner bot
(`BotConfig::always_allowed_commands`, `agent::bot::always_allowed`), with the backend it was granted on. A
later request for it is answered from the grant without a card, in any thread of the bot and in its background
work, choosing the agent's allow option. Two guards come first: never under a ceiling, and never in a plan
thread — there the request still comes to the user. The grants ride in the bot's config, so clients list them;
revoking one (`revokeAlwaysAllowedCommand`) removes it in the host, and a bot form save never changes them
(`hub::patch`). Only commands are remembered: a file edit has no command line to match on. A `reject_always`
answer is not remembered across sessions.

## Outside sources

An outside source is an MCP app with a token, a session on this computer without one, a cloud assistant, or another
computer over [codync-network](../features/codync-network.md). Each call acts at

`min(the source's row for the bot it touches, the call's accessLimit)`

- The row comes from the computer's [access rules](../features/codync-network.md#access-rules), per bot
  (`Principal::level_in`, `clients.rs`); a call touching no bot uses the rows naming any agent
  (`Principal::level_anywhere`). `Caller::ceiling_in` (`control/mod.rs`) takes the lower of that and the level the
  call was admitted at.
- `accessLimit` (`control/mod.rs`, `level_arg(args, "accessLimit")`) can only narrow a call, never widen it.
- An action on an existing thread passes `access::within(thread level, caller level)`
  (`threads::resolve_to_act`): a thread above the caller is refused `mode_escalation_denied`.

## A thread's level

Every thread works at one level (`work::external::level_of`). It is the cap for what may act on it and for whom it
may message, and it is the same as the ceiling its turns run under (`work::access_of`, set at the start of each of
its turns in `Actor::begin_task_source`, `agent/bot/turn.rs`). The level is kept on its task (`Task::started_by`),
so a host restart doesn't widen it.

| The thread was started by | Its level | Its turns run under |
|---|---|---|
| An outside app (`thread_launch`) | the level the call acted at (`StartedBy::level`) | that level's ceiling: Ask, Auto (Ask where the OS sandbox can't hold its agent) or none at Allow |
| The user, in a mode they picked or in the agent's default mode | Allow | no ceiling; its agent's mode decides what it asks |
| The bot's chat (`add_task`) | Allow | no ceiling; the bot's thread mode |
| A routine's run | Allow | no ceiling; it acts as the bot (`routines`, `team`) |

An outside app's thread below Allow runs in the OS sandbox (`sandbox::Profile::AppThread`, details in
[MCP access](../features/mcp-access.md#levels)): only its folder writable, Codync's data folder hidden, and its Codync
servers reach the host with a token bound to it (`sandbox::Grant`, kind `app`) that the host takes only for those
servers' methods and always as that thread. So whatever its agent runs, it reaches the host only as that thread, under
its ceiling. Where the sandbox can't hold it, an Auto thread's turns run at Ask (`work::ceiling_of`), where every
command waits for the user.

A thread that isn't an outside app's has no ceiling, whatever its agent's mode, so it counts as Allow: an app or an
app's thread below Allow can't reach it.

## Host tools under a ceiling

A turn under a ceiling calls only the host tools in `UNDER_CEILING` (`host/src/chat/team/ceilings.rs`):
`send_message`, `send_file`, `request_decision`, `react`, `publish_artifact`, and tools that only read (`list_*`,
`work_status`, `recall_task`, `read_progress`, `search_memory`, `search_history`, `read_memory`). Every other one
(`ask_chat`, `message_bot`, `edit_memory`, routines, follow-ups, dev servers, the bot's profile, skills or fallbacks)
is refused, and so is any tool added later until it is listed. The check runs on every bot tool call
(`api::bots::call`, `Ceilings::check_tool`). A thread's own `tell_thread` and `work_status` are exempt: they reach
only threads at its level or below (next section).

## Who talks to whom

Planned: under [trust domains](../plans/trust-domains.md) a message is no longer refused for its level; it carries its
source's level, and the turn that handles it is held to the lower of that and the recipient's own mode. Below is what
holds today.

Between threads of one bot (`work::peer`, [details](../features/work.md#who-talks-to-whom)):

- A thread messages only threads at its own level or below. One above it isn't listed and refuses the message
  (`above`, without naming it): `peer::check_target`.
- Down a level, a message can't ask for an answer (`one_way`): the thread below couldn't send one back. The thread
  below reads it marked as from a thread it can't reach.
- At one level, both ways, with `reply`.

A thread and its bot's chat:

- **`ask_chat`** (a thread asks its chat) is only for a task the chat handed out (`Source::Bot`,
  `ask_chat::put`, refused `not_handed_out` otherwise), and it is not a host tool allowed under a ceiling. An outside
  app's thread can't call it at any level: its task isn't the chat's. Those of the chat's own tasks all run at Allow,
  as the chat does, so the chat never answers a thread below its own level.
- **Reports**: what an outside app's or the user's thread comes to is reported nowhere: it never becomes a turn of
  the chat (`work::deliver`). A routine's run reports to the routine; the chat's own tasks report to the chat.
- **The chat acting for a thread**: the chat takes a turn only for its own tasks' reports and questions, which run at
  its level. Nothing a thread below Allow sends reaches the chat.

Bots and other bots (`message_bot`, [bot collaboration](../features/bot-collaboration.md#how-a-message-runs)):

- From a bot's chat on this computer: the recipient works in its own conversation chat with its own folder, tools,
  memory and mode. No ceiling: both are the user's bots, and the sender's own turn ran at Allow.
- From a thread: only a routine's run may (it acts as the bot); any other thread is refused (`work::acting_as`). A
  thread under a ceiling is refused before that (`message_bot` isn't in `UNDER_CEILING`). The answer goes back to the
  run's thread (`work::run_reply`), which works at the bot's level like the chat it would otherwise reach; an answer a
  network rule holds to a ceiling still goes to the chat, whose turn takes that ceiling, and the run is only told so.
- From an outside app, session or cloud assistant: it needs Ask or more on that bot, and the recipient's turn runs
  under that row's level as its ceiling.
- From another computer: the recipient's turn runs under the stricter of what that request was asked with and the
  conversation's network rule (`agent/bot/queue.rs`, `crate::access::stricter`); a reply to this computer's bot runs
  under its rule too (`Queued::BotReply`).

## Who runs at which level

| The one asking | What it asks for | Runs at | Example |
|---|---|---|---|
| An app at Ask | `thread_launch` on a bot in Bypass permissions | Ask | the thread's every request is a card, though the bot's chat asks nothing |
| An app at Ask | `thread_send` to the bot's own thread | refused (`mode_escalation_denied`) | that thread runs at Allow |
| An app at Allow | `thread_launch` with no mode | Allow, the bot's thread mode | a Bypass bot's thread asks nothing |
| An app at Allow, `accessLimit: ask` | `thread_launch` | Ask | the limit narrows the call |
| An app at Auto | `thread_launch` | Auto inside the OS sandbox; Ask where it can't run | its agent changes only its folder |
| An app's thread at Ask | `ask_chat` to the Bypass bot's chat | refused (ceiling, and `not_handed_out`) | the chat does nothing for it |
| An app's thread at Ask | `tell_thread` to the chat's own thread | refused (`above`) | that thread runs at Allow |
| An app's thread at Ask | `tell_thread` to another app's thread at Ask | sent; the other runs at Ask | same level, both ways |
| An app's thread at Ask | `edit_memory`, `start_dev_server`, `message_bot` | refused (ceiling) | it says in its last message what it would do |
| An app's thread at Ask | `send_file`, `request_decision` | at Ask: shown to the user | the user decides on the card |
| The chat's own thread | `tell_thread` to an app's thread at Ask | sent one way | the app's thread can't answer it |
| The chat's own thread | `ask_chat` | the chat answers at its own mode | both run at Allow |
| A bot's chat on this computer | `message_bot` to another bot | the recipient's own mode | a Bypass recipient asks nothing |
| A session at Auto | `message_bot` to a bot | Auto | the recipient's requests are cards |
| Another computer under an `ask` rule | a request to a bot | Ask | it can't call `message_bot` from there |
