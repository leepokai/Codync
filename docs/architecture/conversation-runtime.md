# Conversation runtime

- **Chat ≠ session**: a bot is one endless transcript (SQLite `entries`, ordered by `seq`); the ACP session underneath is reopened with `session/resume`, or `session/load` on an agent without it, or replaced by *New session* (the bot's menu, or `/new`). The chat says so only for New session, with a divider the user started; it never says when the session underneath changes otherwise (a model or folder change, a failed resume); only a rollover's handoff card mentions a fresh conversation ([context and memory](../features/context-and-memory.md)), and one line says when another agent takes over or the bot's own comes back, or when the user moves the bot to another agent or login profile (its next message carries a recap: [agent fallbacks](../features/agent-fallback.md)); a move to another folder, or a switch of model on a bot or thread whose actor holds a session, carries the same recap with no line.
- **Rewind**: the user takes a bot's own chat (or a task's thread they may write to, never a group) back to one of their messages (`rewind`, `agent::bot::rewind`): it and every later entry are marked `removed` + `rewound` and re-emitted, so every client drops them through the usual upsert (no client-side deletion), the session is let go, and the next message opens a new one with a size-capped recap told as a rewind (`Change::Rewind`); with `folder` the bot's own folder goes back to the version its turn started from. What left the chat stays: [rewind](../features/rewind.md).
- **Agent fallbacks**: when the bot's agent can't answer (out of usage, rate limited, signed out, won't start), the next agent in its list carries the same turn on, told what the last one did; each agent keeps its own session, parked while another answers, and agents rest computer-wide until they recover: [docs/features/agent-fallback.md](../features/agent-fallback.md).
- **Agent processes**: a bot's agent starts on its first message and keeps its sessions loaded between messages. A session unused for the agent's idle stop is closed (agents with `session/close`; a routine run's session as soon as the run ends), and once all of them are idle the agent stops with everything it started, as it does right after a routine run when no other session is open; the next message starts it again and reopens the session (`agent/bot/lifecycle.rs`). A routine run's session the agent can't close (Cursor has no `session/close`, or the close failed) goes with the agent instead: it stops as soon as nothing runs or waits, even with the bot's own chat open, and that chat reopens its session on its next turn; otherwise every run would keep a set of MCP servers until the bot sat idle, which a bot on a short schedule never does. The idle stop counts from each session's last turn's end (a compaction turn doesn't count), or from when work the agent reported running in the background last ended, if later, and follows the bot's prompt cache ([idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)): a bot's own agent whose reopened session reads the provider's cache (Claude, `Adapter::resume_reads_cache`) stops after 10 minutes, since the cache, not the process, carries the next message; any other bot's own agent stops 5 minutes past its session's cache TTL where that is exact or learned from turns (its lower bound, `codync_mem::cache_ttl`, [live TTL](../features/context-and-memory/cache-lifetime.md)), and after 30 minutes when it is only a provider's minimum or unknown; a thread's agent keeps 30 minutes, though its task's end usually stops it first; a working thread with nothing running or waiting is asked for its report as soon as that happens, not at its stop, and one found at its stop in no phase is asked too instead of stopped ([phases](../features/work.md#phases-and-whose-move-it-is)). The rebase ([context and memory](../features/context-and-memory.md#compaction-and-rollover-hostsrcagentbotcompactionrs-rules-in-codync_memcompaction)) is checked on the idle tick before the stop, and a stopped agent is started for it when its condition holds (the cache about to expire or gone, something to fold); it then stops the agent itself, but for a compaction [beside its work](../features/context-and-memory/compact-beside-work.md). An agent the next host adopts ([agent shim](agent-shim.md)) keeps its last turn's end, so a host restart doesn't give it a new wait. Nothing is released mid-turn or while a queue, approval or request waits, nor while the agent reports work still running in the background ([work](../features/work.md#background-work-its-agent-reports)). On macOS and Linux an agent leads a session of its own, and stopping it ends every process group in that session, so an MCP server in a group of its own (Codex starts each one so) stops with it (`crates/agent/src/process.rs`). Agents that can't reopen sessions stay, and so do agents with something running detached in a session of its own, like a dev server from Claude Code's shell tool (stopping the agent would orphan it); MCP servers don't count, even in a process group of their own as Codex starts them, and neither does a session the agent's own program or one of Codync's MCP servers leads, with what runs in it, or a process the agent's program starts to lead a session of its own, without what that one starts (Codync's own adapter, `codync-host agent-native`, starts each session's `claude` or `codex` that way: that session, with all it holds, is the agent itself) (OpenCode 2.x starts its engine, `opencode serve --stdio`, each MCP server and its terminal daemon, `opencode-pty daemon`, that way; they end with the agent). A background command from OpenCode's shell tool runs under that daemon and still holds the agent. A shell or an interpreter as the agent's program (`node`) exempts nothing, and what an MCP server from the user's own agent config starts still holds the agent. Codync's Codex adapter runs each session on a `codex app-server` of its own ([native adapters](native-adapters.md)), so closing a session stops its MCP servers with it. Windows has no sessions to tell a dev server from an MCP server, so there the agent's job is checked instead: anything that isn't the agent or Codync's MCP servers holds it, which also keeps an agent with an MCP server from the user's own config or a shell it keeps open, and one with no MCP server left, whose own last process can't be told from a dev server (`agent/bot/background_work.rs`). A dev server the bot starts with `start_dev_server` belongs to the host and doesn't hold the agent ([dev servers](../features/dev-servers.md)). Before a turn on a session an OpenCode 2.x agent already holds, the host checks that one of Codync's MCP servers still runs under it, once it has seen them there: OpenCode drops them after an idle hour, and none left stops the agent and reopens the session in a new process, unless (macOS, Linux) it runs something detached, which keeps it without them until that work ends (`agent/bot/session.rs`, [OpenCode](../upstream-agents/opencode.md)).
- **A broken actor** (a panic) is replaced, and its turn goes on: [when a bot's actor breaks](conversation-runtime/broken-actor.md).
- **Group chats and replies** are host features every client drives through the same methods (`send` with `replyTo`, `createBot {kind: group}`); clients never route, parse mentions or build quotes themselves. A group is a roster row whose members answer from a chat of theirs in that group, beside their own chat and outside their box (Grok Bot's room turns); a member speaks up there by itself when work or a follow-up it started there comes back; a reply stays in its chat and session, its quote read before its text: [docs/features/groups-and-replies.md](../features/groups-and-replies.md).
- **A session that fails** with an internal error its agent gives no category (JSON-RPC `-32603` without `data.errorKind`, or on OpenCode a `data.errorName` Codync knows) is closed right after the turn, when the agent can close and reopen sessions: Claude's adapter otherwise answers every later prompt on it with "The Claude Agent session has ended". The next message reopens it and the conversation carries on (`acp::may_end_session`). An agent kept running since an earlier turn that refuses a *new* session with such an error (its files went from under it, or it lost a connection) starts again once and the message goes on, unless its words name [a limit, no credit or a missing model](../features/agent-fallback/error-words.md), or that would end work it still runs or a chat it can't reopen (`broke_while_kept` in `agent/bot/session.rs`).
- **Lead bot**: the host makes the first one per computer (`chat/lead.rs`), and the user may pick another (`setLead`), have none (`removeLead`) or delete it; placed in the roster like any bot, never hidden; its instructions ask for initiative, the *Check in* routine made with the first runs twice a day, and it opens a call with a turn of its own (`Cmd::Prompt`, no user message): [docs/features/lead-bot.md](../features/lead-bot.md).
- **Follow-ups**: a bot sets itself one later turn in the chat it is in (`follow_up` on the `routines` MCP server: its own chat, or its chat in a group), to look at something again; when it is due the host starts that turn in that chat's session with the bot's note, and `(pass)` keeps it silent. Routines are the user's standing work, done by a thread of the bot away from the chat, each with a progress note its next run reads: [follow-ups](../features/follow-ups.md), [routines](../features/routines.md#progress-note).
- **Work**: a bot hands long work to threads of its own through its event box, so its chat keeps answering; how the chat, its threads, the box, seats, locks and reports fit together is [below](#bots-threads-and-work), every rule in [docs/features/work.md](../features/work.md).
- Bot discovery uses `team.list_bots`. The built-in [message router](../features/conversations.md#sending-a-message)
  validates `to` and `text` against the current session. A direct user turn in a thread replies there and creates
  no coordinator turn. A delegated round has its own report. A finished-task query runs in a fork. No answer goes
  into a chat by itself: a fork reads it and hands on what counts ([records](../features/conversations/records.md)).
- **Talking between bots and threads is asynchronous**. A receipt acknowledges admission. Answers and failures
  arrive later. A caller can finish its turn immediately.
- **Brakes**: anything Codync does on its own to keep usage or work from running away (slowing down, pausing, refusing) is off by default, sits in the bot's Settings under **Limits** (a group's in the group's, the session wake-up limit on the Network page) and is adjustable (a switch and the number it acts at): [usage brakes](../features/usage-limits.md#usage-brakes), with the limits that aren't brakes.
- **Context & memory**: every session is [append-only](prompt-format.md#append-only) (a fork copies its source's instructions to the byte and opens with the servers its source opened with); instruction snapshot frozen for the whole session, the agent's own compactions included (Claude gets it as a system prompt; what a summary may drop is sent again) until the rebase, Codync's every compaction of a bot's own chat but one beside its work, renders it anew and stops the agent to reopen the session with the current launch settings, profile edits, paragraphs a frozen prompt predates, memory changes (one line naming the files), connectors and computers as warm patches (`<warm_patch kind="…">`) with the next message, a stopped agent's warm reopen with the servers its session opened with, memory in the host (a layer shared by all bots and one per bot, written by the user, the bots' tools and dreaming), busy-time messages folded into one turn or steered into the running one, interrupted turns resumed: [docs/features/context-and-memory.md](../features/context-and-memory.md).
- **Prompt text**: what the host puts in a model's prompt (a session's instructions, notes, a message's id, briefs, reports, replies, rooms, handoffs) is XML tags around ordinary Markdown, built by `host/src/prompt`, outside words escaped so they can't close their tag or pass for Codync's: [prompt format](prompt-format.md).
- **Chat shows only**: user messages, the bot's messages (`data.final`: each `send_message` to `user` from the built-in `chat` MCP, Grok Bot's way, also between turns from work the agent goes on with in the background, into the bot's own chat with a *done* alert, unless the user stopped its last turn; a turn that sent none falls back to its last text, unless it reacted to the user's message instead or passed), permission cards, notices. Nothing streams into a bubble; narration, thoughts, tool calls, plans are trace entries, kept but never shown as messages (with [Show thinking details](../features/chat-messages.md#while-it-works) on (Settings › Chat), the live activity unfolds the running turn's steps, without the bot's `bookkeeping` tool calls): [docs/features/chat-messages.md](../features/chat-messages.md).

## Bots, threads and work

The one map of how a bot's chat, its threads and the rest of what runs for it fit together. Each rule, the wire and
the tests are in [work](../features/work.md); the words (bot, chat, coordinator, task, brief, thread, worker, report,
event box) are the [Names](file-structure.md#names) table's.

```text
                         bot (BotConfig)
 user ──── send ───────▶ chat: actor + agent + main session ──▶ messages, cards, alerts
                           │ add_task                 ▲
                           ▼                          │ records, read as a turn starts (Cmd::Records wakes)
 routine run ─────────▶ event box (kv work.<bot>) ────┤
                           │ dispatcher: maxThreads seats
                           ▼                          │
 startThread / MCP ────▶ threads: thread bots, each its own actor + agent + session
```

A thread's report and what it asks its own bot with `send_message` go to the bot's side session in their (bot, thread)
conversation, in the [round](../features/conversations.md#rounds) open there. Once that is over, on a question [while the
thread works](../features/conversations/rounds.md#while-a-thread-works), what the side session handed on, or else the
report as it came, is the one turn the chat gets.

**What runs an agent.** Everything that does is a bot row with an actor (`agent/bot/`), its own agent process and
sessions, so a turn anywhere is keyed by a bot id:

- **The chat**: the user's conversation with the bot. Its agent, the **coordinator**, works in the main session: it
  plans, hands work on and tells the user what came of it.
- **A thread** (`BotConfig::thread_of`, id `thread-<uuid>`) and its agent, the **worker**: started for a task, its config copied from the bot
  (agent, approvals, computer use, Manage the team) and kept in step with it (`work::bot_changed`); in
  [Thread settings](../features/work.md#thread-settings) it runs the bot's threads' agent instead. Its session is a
  fork of the chat's, told its task after the copied history, or a new one told the chat so far
  ([how it begins](../features/work.md#how-a-threads-session-begins), [append-only](prompt-format.md#append-only)). It
  works one task per turn, may go on to a task that follows (`after`) in the same session, and ends when nothing is
  left; its transcript stays. No client lists it as a bot.
- **A group chat** (`chat/group/chats.rs`, id `groupchat-<group>.<bot>`, `BotConfig::is_group_chat`): the bot's chat
  in one group, one per member and group, answering that group's room turns. It is another chat of the bot's, with
  its own chat's tools, rules and instructions (its messages, files
  and artifact cards post in the room), and outside the
  box: no task, no seat ([groups](../features/groups-and-replies.md)). Its session
  [begins as a fork of the chat's](../features/bot-collaboration.md#how-a-conversations-session-begins), a room's too,
  so it knows that chat and nothing of it is pasted into its turns; one that [can't be a fork](../features/agent-fallback/session-that-cant-fork.md) is told it once, ahead of its first message. Every page, a group's too, forks each side again in every [round](../features/conversations.md#rounds). Its work tools act on the bot's one box; a task
  it adds reports back to it, and the bot tells the room ([starting work from a group](../features/groups-and-replies.md#starting-work-from-a-group)).
  Threads and group chats are the bot's side rows (`store::is_side_id`), which no client lists as a bot.
- **The box of threads without a bot** (`chat/work/plain.rs`): one hidden bot per computer whose threads run an
  agent with nothing of Codync's ([threads without a bot](../features/work.md#threads-without-a-bot)).

**Where a task comes from** (`Source` in `chat/work/tasks.rs`):

| Source | Waits for a seat | Its result | The user may write to its thread |
| --- | --- | --- | --- |
| The bot (`add_task`, from its own chat or its chat in a group) | Yes | For delegated rounds only (a direct follow-up to ended work stays in the thread), a report: its (bot, thread) conversation's, from which the chat hears what its fork hands on, or in a group, a turn of its chat there, where it speaks up (a record in its own chat when it left the group) | Yes |
| A routine's run | Yes | The routine's message in the chat, with no turn of the bot's | No: read only |
| The user (`startThread`) | No: starts at once | Stays in the thread | Yes |
| An outside app over [MCP](../features/mcp-access.md) (`chat/work/external.rs`) | No: a user's thread, marked `startedBy`, its turns held to the app's level (`work::access_of`) | Read by the app (`thread_read`, `thread_wait`), reported nowhere | Yes |

Another bot's `send_message` to `bot:<id>` request is not a task: it is a turn of the recipient's chat in their conversation, and
what that turn hands to `add_task` is a task of the first row.

The bot sees and steers only its own work (its tasks and runs: `work_status`, `recall_task`,
`update_task`, `steer_task`, `send_message` to `thread:<taskId>`); a thread the user or an app started is not its.

**Seats.** **Threads at once** (`maxThreads`: 1 to 99, or Unlimited, the default) is a per-bot ceiling on the bot's own work;
the computer has none. The dispatcher (`dispatch::standings`, one pure function, run whenever the box or a thread
changes) starts a task that follows one that ended in that thread first, then the rest in order, while a seat is
free, the bot's own turn is over (not for a task from a group chat or a conversation), and the agent is not near its usage limit for a bot that slows down there (near it, one thread at a time); the
rest wait with a reason on the wire (`wait`). A thread waiting on the user keeps its seat, and a task that follows
goes on in its idle thread only when a seat is free: only a message the user writes to an ended thread, a card they complete there, or a lowered ceiling can leave the
count above it ([the dispatcher](../features/work.md#the-dispatcher)).

**Where it works.** The bot lives in its own folder; its projects are the user's folders it sends work to. A
thread works in the folder its task names, else the default project, else the bot's folder, and gets a git
worktree by the bot's worktree mode or the task's own `place`
([where a thread works](../features/work.md#where-a-thread-works)).

**What reaches the user.** The chat shows only what needs the user: a thread's approval and choice cards, its
agent's sign-in, its files and artifacts are entries of the bot's chat, marked `data.thread` / `data.task` and
answered there or in the thread; its last message on a task is its report, and reports that arrive together are
one turn of the chat. Everything else is in the thread's own transcript (`threadEntry` events). Outside the
chat a bot counts as working while its box holds anything unfinished (`bot.outside`).

**Phases and background work.** A working task's thread is always in one phase, which says whose move it is: `turn`,
`background` (work it started runs on: a build, CI; never taken for stuck or idle), `awaiting` (the user, its bot's
answer, another bot's or [another thread's](../features/work.md#threads-talking-to-each-other) answer to its message, a resend) or `settling` (nothing runs or waits: the host asked it for its report once, with a 15-minute
deadline) ([phases](../features/work.md#phases-and-whose-move-it-is)). A thread whose turn ends while work it started
still runs has not finished: its task waits on that work, and once it ends the thread reports. Claude's adapter
reports such work itself; when it ends, the agent's own turn becomes the thread's turn
(`AgentTurn::Own`) or joins the one running (`AgentTurn::Joined`), and its end ends the task's round
([background work](../features/work.md#background-work-left-running)). "Joined" elsewhere means a steered
message taken into the running turn (`Steer::Joined`, [context and memory](../features/context-and-memory.md)).

**Talking to a thread.** The user writes to a thread of their own or of the bot's own task as to a chat: queued
while its turn runs, Send now, and a message to an ended task reopens it. They can also switch the model, agent or login it
runs on (`setThreadModel`, [a thread's model](../features/work.md#a-threads-model)) and its permissions, Fast mode and compaction (`setThreadOptions`, [a thread's permissions](../features/work.md#a-threads-permissions-fast-mode-and-compaction)), and see the GitHub pull request it is tied to (`work[].pr`, looked up with the user's own
`gh`). Ended threads leave the box for the archive after a week and are deleted as the computer's
`threadKeepDays` says (30 days after they last ended by default) ([older threads](../features/work.md#older-threads)).

**Shared resources.** The chat and the bot's threads may all have computer use and Manage the team, so two locks
keep them apart: the **computer lock** (`screen/lock.rs`, one per computer: one session's turn uses the computer
at a time, from its first `computer` call until that turn ends or waits on the user, a `computer` call still
running keeping it until that call ends; others wait up to two minutes) and the **team lock** (`chat/manage/writes.rs`, one per computer: a change to the team is checked against
what its approval card showed and its manager's own settings, at the moment it is written)
([computer use](../features/computer-use.md), [team management](../features/bot-collaboration.md#team-management)).

**Not threads.** A [follow-up](../features/follow-ups.md) is one later turn the bot sets for itself in its own chat
(never to wait on its own tasks: their reports come by themselves). A [`/side` question](../features/marketplace.md#commands)
is answered by a throwaway agent from a snapshot of the chat (`chat/side.rs`: the bot's own permission mode, inside the
OS sandbox read only, its requests on approval cards the user answers; none where no sandbox holds the agent), outside
every session. A [group](../features/groups-and-replies.md) has no agent of its own.

## Conversations

They run in [rounds](../features/conversations.md#rounds) (`chat/rounds/`), as a group does: two tables
say whose turn it is and what became of each question, so a new host goes on from there. Display copies of
delegated instructions and reports are never read as messages. What a side session hands on goes to its home's
records, which its next turn reads ([records](../features/conversations/records.md)).
