# Bot collaboration

Create two or more bots normally, giving each a clear name, description, projects and agent. Then message one:

> Ask Reviewer to inspect the changes in /path/to/project. Have it report bugs without editing files, then summarize its findings for me.

Every bot receives the built-in `team` MCP server. `list_bots` returns the other visible bots' IDs, kinds, descriptions, agents, folders (`cwd`: the default project, else the bot's own folder; and `projects`) and status. `chat.send_message({to:"bot:<id>", text})` queues a self-contained request and returns at once, so the sender never waits: it ends its turn (or keeps working) and the answer comes back to it later as a new turn, where it answers you. The same tools work across ACP backends that support MCP servers.

Two bots talk in **their conversation**: a [group](groups-and-replies.md#two-bots-conversations) whose members are exactly the two of them, made by the first request between them and kept for all that follow. You read it and write in it like any group. Each request and each reply is an ordinary message there, and each bot's own chat gets one row per request linking to it. There is no additional team setup screen; a lead bot can set up the team itself (see Team management).

## Bots on other computers

When this computer is in a network with the user's other computers, `list_bots` also lists their bots (ids
`name@computer`) and `send_message` to `bot:<id>` reaches them: the request travels as a letter, runs in that bot's conversation
with the sender on its computer, and the reply comes back as the same reply turn. `list_bots` takes `query`, `computer`, `online`, `kind`
(`codync`, `claude-code`, `codex`, `terminal`, `cloud`, `other`), `limit` and `cursor`. Each computer keeps its own
conversation, with its bot as the only member and the other side as `conversation.peer`, so what you write there only
your bot sees. Setup, roles and limits: [codync-network](codync-network.md).

`list_bots` also lists the account's cloud assistants (`chatgpt@cloud`, kind `cloud`). `send_message` to `bot:<id>` to one leaves a
letter in its mailbox on this computer (never crossing to other computers), and its answer comes back as the same
reply turn. A bare name resolves to a bot here, then a session here, then a cloud assistant here, and only then to a
bot on another computer; `x@cloud` and `name@computer` are never ambiguous:
[mailboxes](cloud-assistants.md#mailboxes).

## What the host stores

The conversation is a bot record with `kind: "group"` and `conversation: {peer?: {id, name}}` (absent on every other
bot): `members` holds both bots, or only this computer's one beside a `peer` (a bot or session on another computer, or
a cloud assistant). Its `name` is "A ⇄ B", kept current by the host.

- A request is an `agent` entry there, `data.author` the asker, with `data.request {id, from, to, status, hops,
  origin?, links, relaying?, detail?}`: `status` is `queued`, `sent`, `completed`, `failed` or `cancelled`, `origin`
  the conversation it was asked from (none: the sender's own chat), `links` the rows that mirror its status.
- The reply is an ordinary `agent` entry; a failure or cancellation is an error notice there.
- Each of this computer's two bots gets a link row in its own chat: a `notice` with `data: {text, style: "info",
  conversation: {id, name, status, incoming}}` (`text` the request, shortened; `name` the other side's; `incoming` on
  the asked bot's, so its chat reads "From" rather than "Messaged"). A thread that asks has the row in its own
  transcript too.
- A thread's request names it: `data.fromThread {taskId, title, botId, app?}` on the request and on the rows. The clients
  put its title in the author's place ([who is who](conversations.md#who-is-who)), and it opens the thread, on the desktop [beside the user](../design/ui-conventions.md#threads-open-beside-the-user)
  (`outside_thread_opened`, `kind`: `question`). A chat's and
  each thread's messages in a row keep their own name over them; a bot's answer names no thread, a thread's names it
  too, and so does all it says there after its work is over, its report included (`thread_reply::sign`).

Notices an older host wrote (`delegationId`, `botMessage`) stay as plain text rows; nothing is migrated, and one left
open is closed at start.

## How a message runs

- A request wakes only its recipient, in its chat for the conversation (the same session a group member has: [groups](groups-and-replies.md)), so the recipient's own chat stays free and takes no thread of its box. It runs with the recipient's own folder, tools, memory and permission policy; permission cards appear in the conversation. Which level each sender's request runs at: [permissions](../architecture/permissions.md#who-talks-to-whom). Its session there [begins as a fork of the recipient's own chat](#how-a-conversations-session-begins). The sender's transcript is not copied. Requests are not treated as user facts by the memory keeper.
- `send_message` to `bot:<id>` returns `{requestId, status: "queued"}` as soon as the request is admitted. Nothing waits on another bot, so there are no wait cycles to guard against and no wait limit. Different bots work concurrently; requests to the same recipient in one conversation are answered one at a time.
- **Answering**: `send_message({to:"bot:<id>", text, replyTo})` answers an open request and returns `{requestId, status: "completed"}`. Inside the conversation, anything the recipient sends its peer with `send_message` to `bot:<id>` is the answer, a question back included. If it ends its turn without answering, and nothing it started for the request is still running (a [task](work.md#other-sources) it added from there, a request of its own, a card waiting for you), the host sends its last words instead, so the sender always hears. A task added from the conversation reports and asks its questions back there.
- Longer work goes to `add_task` from the conversation: the request stays open until the thread's report comes back.
- The reply reaches the sender where it asked from, as a turn of its own: its own chat (a `<bot_reply from="Owen" request="<id>" outcome="replied">` saying `Owen replied to your send_message request <id> ("<request>"):`, quoting the first 1,000 bytes of the request) or, when it asked from a conversation, that conversation, or, when a [thread](work.md#asking-another-bot) asked, that thread. An answer [held](codync-network.md#ceilings-auto-and-ask) below `allow` to what its own chat asked goes to its side session in that conversation instead, and reaches the chat as a conclusion (below). Replies that arrive while the sender is busy are taken together. A reply turn isn't the user speaking: memory doesn't take it as your words.
- **Your messages**: in a conversation of two bots here, `@name` picks who answers, otherwise both answer in turn. Whoever is speaking finishes its turn, then yours is next, ahead of requests and reports that haven't started; those still run afterwards. @-mentions between the two call no one: only a request wakes the other.
- **Conclusions go home.** A conversation settles when no request in it is open, no side session's turn runs and no card waits (`chat/team/conclusion.rs`). Each side session of this computer then hands its bot's chat a conclusion: all it submitted with `report_conclusion` since its last one. A side that submitted nothing hands on only what its chat waits for, as it came: a task's report, or the answer to what the chat itself asked ([conclusions](conversations.md#conclusions)). What a side submitted shows in the chat as a notice of its own, "Settled with Owen: …" (`data.conclusion`, [its fields](conversations.md#what-the-capsule-says), apart from the link rows, which the clients fold into one line per run and close with it); words handed on as they came show none. Either is a turn of the chat that reads `<conclusion from="Owen" level="allow">…</conclusion>`; its reply goes to the user. A conclusion from a side session below `allow` wakes the chat too, at the chat's own mode, marked as the other party's words (a `conversations` note), never as an order. A later message reopens the conversation, and it hands on a new conclusion when it settles again. A conclusion not yet read survives a restart, and one handed on is never handed on again (the newest entry it covered is kept per side session). A side that is a thread (two threads of one bot [talking](work.md#threads-talking-to-each-other)) gets its conclusion as words in its thread, read at its next step with no notice; one whose task has ended gets none (`conclusion_lost`, `why: home_ended`). One that couldn't be handed over for another reason (its transcript wouldn't save) waits for the next try or the next host start.
- In a group, bots talk in the open: a member's chat in a group refuses `send_message` to `bot:<id>` (`work::acting_as`, analytics `group_message_bot_refused`), telling it to @-mention the bot instead ([groups](groups-and-replies.md#how-a-group-answers-hostsrcchatgrouprs-grouproomsrs-grok-bots-design)). A conversation doesn't.
- Native Claude Code/Codex subagents remain managed by the harness. Codync does not turn them into permanent bots or override their delegation settings.
- A request or reply from a computer whose network rule is `auto` or `ask` holds every turn of the bot's side session in that conversation to a [ceiling](codync-network.md#ceilings-auto-and-ask); the bot's chat is never held.

The team tools add no task scheduler or isolated worktrees. Give bots explicit file ownership when they share a working directory.

## How a conversation's session begins

Each bot's session in a two-bot conversation opens as a fork of its own chat's (`session/fork`,
`host/src/agent/bot/fork.rs`), so it answers knowing what the bot has been doing. The fork keeps the chat's tools,
instructions and settings to the byte, so its first turn may reuse the cached prefix; its role
there comes as the first message after that history ([append-only](../architecture/prompt-format.md#append-only)). That is every time such a session
opens: the first request, the other bot's first turn there, and again on the first turn after a [settled exchange](conversations.md#one-history-a-new-fork-after-settlement) or a lost session. The first message says it is a copy and that anything unfinished in it stays the chat's. In a conversation (not a
group) the bot may answer from its chat with you, sharing what a request needs of it, whatever the other side's level:
you decided the shared prefix (and the prompt cache it keeps warm) is worth that a less-trusted side may hear of your
chat ([conversations](conversations.md#who-talks-from-where)). To keep a computer or an app from it, lower or
deny its rule. The chat goes on
untouched, also when it is in the middle of a turn. Every conversation therefore carries the chat's context, and costs
more usage than a session that starts empty.

The fork is of the session the chat is on now, also when both are on a [fallback](agent-fallback.md): it takes the same
agent on the same login, whichever step of the chain that is (`Actor::runs_as`).

It starts new instead when:

| Why (`session_started.start`, `kind: conversation`) | |
| --- | --- |
| `unsupported` | The agent doesn't offer `sessionCapabilities.fork` ([which do](../upstream-agents/acp-protocol.md#fork)) |
| `other_agent` | The chat's session is another agent's or login's: one of the two moved along the chain and the other didn't yet |
| `no_source` | The bot's own chat has no session yet (a new bot, or right after `/new`) |
| `failed` | The agent refused the fork |

A session that starts new is told the chat instead, before its first message: the recap the chat's own next agent would
get (`agent/bot/fallback/home.rs`, [what the next agent hears](agent-fallback.md#a-session-that-cant-be-a-fork)), read as
the chat stands at that moment. Only where the chat has nothing to tell does the session hear that instead (`codync_note
kind="new_chat"`), so it doesn't answer as if it knew. Until 2.65.0 it was told nothing, and still asked to answer from
what it knew of its own work. `session_started.knows` says which: `copy`, `handover` or `nothing`.

A group the user made forks the bot's chat the same way (`kind: room`).

## Stops, failures and restart

- Every request that returned `queued` ends with its sender hearing how: a reply, a failure or a cancellation comes back as a reply turn (`couldn't finish …`), and nothing leaves a request waiting forever.
- Accepted requests survive the sender's completion, Stop, disconnection and deletion. Stop on the sender drops replies still queued for it; a deleted sender's replies are dropped (the conversation still shows the outcome).
- **Stop in the conversation** cancels its open requests, and each sender is woken with the cancellation; a request stopped on another computer comes back the same way. A reply still waiting for its turn there goes to its sender's own chat (`team::reply_home`); one [held](codync-network.md#ceilings-auto-and-ask) below `allow`, as it came or by a rule lowered meanwhile, comes as a conclusion of its own, marked with that level. That includes a request its recipient is taking up at that moment: `Requests::begin` marks it started while it stays among the open requests, and hands its turn nothing to run once a Stop ended it meanwhile (analytics `bot_request_stopped_starting`). Stop in a bot's own chat stops only that chat's turn. Deleting either bot deletes their conversation and cancels what was open.
- Recipient startup failures, crashes, refusals and empty replies mark the request failed and come back to the sender as a failed reply.
- Host restart (`host/src/chat/team/restart.rs`): a request between this computer's bots that hadn't started is sent again. One that had started goes on in the same agent where the next host takes that agent over ([restart and the handoff](conversations.md#restart-and-the-handoff)); elsewhere it stays open while tasks it added are unfinished, and otherwise fails with "Interrupted by host restart", since its work may be half done. A message between a bot's threads (`tell_thread`) fails either way. Requests to or from another computer, or the cloud assistant, fail at start. A reply its sender's turn hadn't taken (`relaying`) is sent again, whole.

## Limits

The host rejects messages to the bot itself, to hidden or deleted bots, and empty or oversized (over 32,000 bytes) ones. With the sender's **Limit waiting requests to bots** on (its `limits.waitingRequests`, off by default, 16 unless moved: [usage brakes](usage-limits.md#usage-brakes)), at most that many of its requests wait to start; off, there's no limit. Only requests waiting to start count: a slot is freed as soon as the recipient starts the request (`MessageLifetime::mark_started`), or when one that never started is cancelled or its admission fails, so a lead's long jobs don't pin its slots. A refusal names the user's limit and says to send more once some start (`requests::Full`; analytics `bot_message_queue_full` with `limit`). Stopping, restarting or deleting the sender does not free slots for its already accepted messages. Why these limits and what comes next: [bot messaging limits](../plans/bot-messaging-limits.md).

Bot request chains have no hop limit by default (#617). With **Limit conversation rounds** on for the bot a chain reaches (`limits.conversationRounds`, off by default, 8 unless moved, 2 to 50), a message that would reach it (or one of its threads) past that many rounds without you is refused (`limit::rounds`, analytics `conversation_rounds_limited`): one brake for every conversation, bot ⇄ bot here and with other computers (the receiving computer checks its own bot's setting and answers the sender with the reason), bot ⇄ thread (`add_task`, an ended thread told to go on) and thread ⇄ thread. How often bots talk is otherwise guidance in the side session's prompt: ask only what it can't go on without, answer in one message, no thanks or progress notes, stop once it has what it needs. Each reply carries the hop count into the sender's reply turn (the highest of the replies it takes); in a thread it stays until a turn on a message the user or an app wrote there, or until the bot's own chat (not a group's), answering the user, passes words on to it (`send_message` to `thread:<taskId>`; a task that hasn't started keeps the new count for its start), and a thread of the bot's own work starts as far in as the turn that added it (`work::thread_turn_starts`). `send_message` to `bot:<id>` reports it in `bot_message_sent.hops`. What can stop a lead that keeps handing work on is the **usage brake** (`limit::brake`), the bot's **Pause bot-to-bot work near usage limit** in its Limits section (`pauseNearLimit`, off unless the user turns it on, at `pauseNearLimitPercent`, 90% unless moved: [usage brakes](usage-limits.md#usage-brakes)): a turn the user didn't start (hops ≥ 1, `limit::hops`: the higher of its reply chain's count and its report's work count) that would message a bot here, while its own agent or the recipient's is past that bot's percent of its plan where that bot has the brake on (any window of the login its next turn starts on, past a resting one (`fallback::starting`), read as `usage::above` reads it), is refused without queuing more work (`limit::PAUSED` tells the bot to say where things stand and end its turn). A request to another computer or a session checks the sender's agent only. The user's own turn (hop 0) always goes. With the brake off on both bots, or when usage isn't known (an agent the host reads no plan for, a stale reading), nothing pauses: such a chain is bounded only by the queue limits above when the user turned them on, a known ceiling accepted since the chains seen run one answer per question. Requests to another computer have no cap of their own since 2.65.0 (the network's 8 handoffs, `guard::MAX_HOPS`, are gone); the receiving bot's **Limit conversation rounds** is the brake there ([codync-network](codync-network.md)). A paused turn leaves one info notice in the bot's chat (`continueChain: true`, its text the whole story for an older client). Its **Continue** button (TUI: `F`, or `F` on the picked notice) calls `continueChain {entryId}`, which first clears the flag (the button goes) and then sends the bot "Continue" as the user's own message, so it works once. A bot that isn't running is refused before any of this, and a notice that can't be updated refuses the press and sends nothing; a message that can't be saved puts the button back to press again, while one that was saved keeps it off even if the bot's actor didn't take it, so presses never stack undelivered messages. "Continue", like any message of the user's, starts a new chain at hop 0, so while usage stays past the percent it buys one more round, then pauses again. `add_task` and `send_message` to `thread:<taskId>` from a turn the user didn't start ([work](work.md)) brake the same way, on the bot's agent and the one its threads start on, with the same notice. Further refusals in the same turn add no second notice; a Continue pressed while the turn still runs waits behind it like any message (`host/src/chat/team/limit.rs`, analytics `chain_paused`).

## The agent's own session messaging

Bots, threads and groups talk only through Codync: `send_message` to `bot:<id>` and their [conversation](#how-a-message-runs),
`send_message` to `thread:<taskId>` between a bot's threads ([work](work.md#threads-talking-to-each-other)), and the rooms of
[groups](groups-and-replies.md). That is the one channel the user can read, that follows
[access levels](../architecture/conversation-runtime.md) and the limits above, and that reaches any agent. Some agents
also have a channel of their own between separate sessions of the computer, which goes around all of that: the user
sees nothing in Codync, and it reaches only sessions of the same agent. Codync closes it in every session it runs for
a bot (its chat, its threads, its group chats, its conversations), unless the user allows it with **Allow the agent's
own session messaging** in the bot's Limits card (`agentMessaging`, off by default, `null` for an agent with no
channel to close; [the Limits section](usage-limits.md#the-limits-section)). The switch holds for all of a bot's sessions at once, never one open and
another closed: its threads and group chats take it from the bot (`work::follow`, `group::chats::follow`), and a
change restarts each one's agent before its next turn (the setting is read when the agent starts). Moving the bot to another agent turns
the switch off again unless the same edit allows it (`session_messaging::settle`). That is also for
the prompt cache: Claude Code reads a session's cache only with the very same tool list as the session it was cached
from (a fork too), and the `ListAgents` deny rule changes that list, so a chat and a thread that differed here would
share no cache. `host/src/agent/session_messaging.rs`; how each
agent's is closed is the agent crate's `session_messaging`.

- **Claude Code** (cross-session messaging, on by default, also in `-p` sessions,
  <https://code.claude.com/docs/en/cross-session-messaging#turn-off-cross-session-messaging>): the session's settings
  get `crossSessionInbound: "refuse"` (what other sessions send is dropped) and a `ListAgents` deny rule (it can't list
  them), in any folder. `SendMessage` stays allowed, since denying it also stops messaging the session's own subagents
  and teammates (the page above says so): a closed session can still write to a session whose name it already knows (one
  the user named with `/rename` or `--name`), and that session drops it too when it refuses; every Codync session
  refuses. Codync's own background jobs (dreaming, naming) and side questions always refuse, with no switch.
- **Qwen Code** (`list_agents` / `send_message` to another running session, on by default,
  <https://github.com/QwenLM/qwen-code/blob/main/docs/users/features/commands.md>): it has no flag or variable for
  this one setting, so `QWEN_CODE_SYSTEM_SETTINGS_PATH`
  (<https://github.com/QwenLM/qwen-code/blob/main/docs/users/configuration/settings.md>) points the launch at a
  system settings file of Codync's (`<data>/agents/qwen-system-settings-<hash>.json`, one per source file, so login profiles with their own never read each other's): the computer's own system settings
  (the variable's file when the user set one) with `agents.crossSessionMessaging: false` added. System settings come
  over the user's and the project's, so it closes in any folder without touching either; an allowed bot launches
  without the variable. When Codync can't build that file (the computer's system settings aren't valid JSON or can't
  be read, or the file can't be written), the agent doesn't start (`agent::session_messaging::apply` fails the launch)
  rather than run with the channel open against the switch; fixing the settings file or allowing the bot's messaging
  lets it start.
- **No channel Codync can close**, checked in the official docs on 2026-12-19:
  - Kilo's `agent_manager` (<https://github.com/Kilo-Org/kilocode/blob/main/packages/kilo-docs/pages/automate/agent-manager.md>)
    is in its VS Code extension only, not the CLI Codync runs.
  - Mistral Vibe's peer session tools (<https://github.com/mistralai/mistral-vibe/blob/main/docs/reference/app-server-protocol.md>)
    exist only when the client advertises `capabilities.sessionPeers`, which Codync doesn't.
  - Amp's agent to agent (<https://ampcode.com/docs/orbs/agent-to-agent>) starts new threads elsewhere, with no
    setting to turn it off.
  - OpenCode's Code Mode can reach its own server's session API
    (<https://github.com/sst/opencode/blob/dev/services/site/src/docs/content/tools.mdx>), and Codex has
    `codex queue --thread` (<https://learn.chatgpt.com/docs/developer-commands.md?surface=cli>). Both go through a
    tool the agent needs for other work, so Codync leaves them alone.
  - Gemini CLI (remote A2A agents are the user's own configuration,
    <https://github.com/google-gemini/gemini-cli/blob/main/docs/core/remote-agents.md>), Copilot CLI (`write_agent`
    reaches its own session tree only,
    <https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference>), Grok Build and
    Cursor (agent messaging within one session, <https://docs.grok.com/build/features/agent-messaging.md>), Kimi
    Code, Cline, Goose and pi have none.

A thread without a bot ([work](work.md#threads-without-a-bot)) keeps the channel: it runs the agent on its own, as
outside Codync, with none of Codync's tools to talk through (no `send_message` to `thread:<taskId>`, no `send_message` to `bot:<id>`), as it keeps the
agent's own memory. The agent's own subagents (Claude Code's `Agent` and its `SendMessage` to them, Codex's
`multi_agent`) work within one session and are never touched. Analytics: `bot_updated` with `agentMessaging`.

## Team management

A bot whose settings have **Manage the team** on (off by default; only the user turns it on, on any client; a client hides the switch for a host that sends no `manageTeam`) also gets the built-in `manage` MCP server, so a lead bot can hire and set up the specialists it needs:

- `list_team`: every agent bot, the manager itself (`you: true`) and hidden ones included, with its setup (instructions, agent, model and its settings, fallbacks, avatar, folder, agent `mode`, whether it manages the team, who created it) and routines.
- `create_bot {name, instructions?, agent?, model?, modelOptions?, avatarColor?, avatarShape?, folder?, routines?}`: a new bot with the agent a client's new bot gets. It manages the team too, and takes the manager's agent mode, connectors and skills, so it can't act more freely or reach more than the manager (a bot whose mode asks can't create bots that don't ask; connectors the user turned off for the manager stay off); it never gets computer use. A manager in one of its agent's own modes, such as Plan, creates bots only on that agent: another may not have the mode. Without an avatar it gets a random look, as a client's new bot does. `routines` are `save_routine` bodies. Bots stop making bots at 20 that bots made (deleted ones don't count), so managers that make managers can't multiply without end; past that the manager asks the user.
- `update_bot {botId, name?, instructions?, model?, modelOptions?, fallbacks?, avatarColor?, avatarShape?, hidden?, routines?}`: any agent bot, the manager itself included; a routine with an `id` replaces that routine (one of that bot's). `fallbacks` (any number of `{agent, model?}`, [agent fallbacks](agent-fallback.md)) replaces the bot's list, also for a bot whose user turned "Let the bot change its fallbacks" off: that switch is about the bot's own `set_fallbacks`. `modelOptions` sets the model's settings (`{"effort": "high"}` for Claude, `reasoning_effort` for Codex, Cursor's per-model options), as `list_team` shows them; it replaces them all, and `{}` goes back to the model's defaults. Before its card goes up, and within the call's approval window (the card waits only for what the check left), a non-empty map is checked against the agent's model list (`agentModels`, `auth::check_options`) for the bot's model, the new one when the call changes it: an id or value that model doesn't list is refused, as a mode is (the list never holds `mode`-category options), so a value the agent would refuse can't keep the bot from starting. A changed model without `modelOptions` drops the bot's settings, so a manager that switches a bot's model and keeps an effort passes both in one call. Turning Manage the team on or off, deleting bots and every other setting stay with the user. No model id sets how the agent approves tools (`opus[mode=acceptEdits]`): the host never sends a model option of the agent's `mode` category. A new agent or model that arrives during a turn (the manager changing its own) restarts the agent once that turn ends, not in the middle of it; this holds for a change from the settings too.

A manager doesn't run other bots' routines. To test a teammate's, it asks that bot with `send_message` to `bot:<id>` to run it with its own `run_routine` (by id), so the run is the owner's: its routine session, timeout, retries, run history and result in the owner's chat. The `manage` instructions say so, the `routines` instructions let a bot do it when another bot asks for one of its own routines, and `run_routine` with an id that isn't the caller's fails with that hint ([routines](routines.md#conversational-setup-and-tools)). A hidden bot can't be messaged, so for its routine the manager asks the user to run it from that bot.

Unless the manager's mode asks nothing (Bypass permissions, Full access, YOLO, Approve automatically: `modes::asks_nothing`; Auto asks), each call first posts an approval card in the manager's chat (Allow once / Deny: its options carry no names, so each client labels them in its own language) whose details list everything it will set: a line per field, then the routines, then the instructions. Every client shows a card's details up to 2,000 characters (the terminal UI wrapped, not cut to a few lines), so a change whose details would run longer is refused before its card goes up. The call waits up to four and a half minutes, under Codex's five-minute MCP tool timeout, which drops a call without telling the server; in a mode that asks nothing it goes ahead (`own_action_approval`, `action: team`, reports which). A turn a network rule holds to a [ceiling](codync-network.md#ceilings-auto-and-ask) can't call `manage` at all, only its read (`list_team`). A card whose call stops waiting (that timeout, the agent's `notifications/cancelled`, which the `manage` process passes on by dropping the call) expires, and the bot goes back to working. The card is a stored action (`host/src/actions/`): it outlives a host restart while the agent's call waits on it, its payload carries what the change was built on, and an approval whose bot changed meanwhile fails saying so. Either way a notice ("Created bot Security Analyst", "Updated Reviewer: model, routines") records what changed. The card is the agent's kind of permission card, answered with `respondPermission`; Claude Code's own permission rules allow `mcp__manage` so it doesn't ask a second time. Routines are checked as `save_routine` checks them (lengths, triggers, timeout, and an `id` must be one of the target bot's), and fields too, before the card goes up.

A bot's [threads](work.md) manage the team as it does when it has Manage the team on: they get the `manage` server, they are their bot in `list_team` (`you`, which lists no threads) and what they create is their bot's (`createdBy`, its mode, connectors and skills), while the approval card, a network ceiling and the notice are the thread's own turn's. Turning the switch off takes it from the bot's threads too.

**The team lock** (`chat/manage/writes.rs`): the chat and its threads, and other managers, may not change the team at once. No change holds a lock while its card waits; each keeps what its card was built on (the target's setup and routines as `list_team` shows them, without their next run or last error; for `create_bot`, the team's bots and their names, where the manager's own changes since, from its chat or any of its threads, don't count, for either; nor do the host's own, such as naming a bot from its conversations; but only when that change is the one since the card, made on what the card showed: one made after someone else's edit doesn't hide that edit, and the card is stale). One change of the host's own does count: the [lead bot](lead-bot.md) it makes in the background at a computer's first start (`chat::lead::ensure`) goes through a plain `create_bot`, so a `create_bot` card already up then is refused as stale, naming "The user or another bot". At the moment of writing it takes the team lock, one per computer, and checks again: one whose card shows what has changed since is refused, saying who changed it ("A thread of Lead changed Reviewer while your approval card waited, so this change wasn't made: look at the team again with list_team and make it on what it shows now"; "The user or another bot" when no manager's change left it so), and the agent looks again. The setup is checked a second time under the save's own lock (`Hub::update_bot_if`, `create_bot_if`, which also re-counts the bots under the manager against its **Limit bots it creates**, `chat::manage::check_created`), so an edit the user makes in a client in between isn't written over. A refusal is `team_managed`'s `stale` error.

A bot made this way records its creator (`createdBy`, next to `createdAt`); clients show "Created by Lead · Oct 20, 2026" in the bot's settings (Profile), and the terminal UI on the settings form's Name row. Only the host sets it: `createBot` and `updateBot` ignore it.

## Code and verification

- `host/src/chat/team/remote.rs` and `directory.rs`: requests to and from other computers, and `list_bots`;
  `host/tests/network_e2e.rs` runs two hosts in one network.

- `host/src/chat/team.rs`: discovery, request lifetime and the reply that goes back (`BotReply`, `reply_prompt`).
- `host/src/chat/team/conversation.rs`: the pair's conversation, a request's messages and link rows, when it counts as answered.
- `host/src/chat/group/speak.rs` and `rooms.rs`: the recipient's turn in the conversation and your messages' turn there.
- `host/src/chat/team/requests.rs`: admission, capacity and chain hop counts; `limit.rs`: the usage brake, the Continue notice and `continueChain`.
- `host/src/agent/bot/` (`queue.rs`, `turn.rs`): queue boundaries, recipient execution, completion and the sender's reply turn.
- `host/src/mcp.rs`: the authenticated local MCP → HTTP bridge.
- `host/tests/team_e2e.rs`: a real host and MCP subprocess, with scripted ACP agents, covering discovery → message → recipient approval → reply turn in the sender's chat → client sync, and a chain past 8 handoffs pausing at the usage brake. No paid provider calls.
- `host/src/chat/manage.rs` (+ its stored action in `host/src/actions/`, its card `Cmd::ShowAction` in `agent/bot/updates.rs`): team management; `host/tests/manage_e2e.rs` walks an allowed `create_bot`, a denied `update_bot`, and cards that end when the turn stops or the agent cancels the call, through the real `manage` MCP process.

Run `cargo test` and `cargo clippy --workspace --all-targets -- -D warnings` in `host/`.
