# Conversation runtime

- **Chat ≠ session**: a bot is one endless transcript (SQLite `entries`, ordered by `seq`); the ACP session underneath is reopened with `session/load`, or `session/resume` on an agent without it (DeepSeek Harness), or replaced by *New session* (the bot's menu, or `/new`). The chat says so only for New session, with a divider the user started; it never says when the session underneath changes otherwise (a model or folder change, a failed resume); only a rollover's handoff card mentions a fresh conversation ([context and memory](../features/context-and-memory.md)), and one line says when another agent takes over or the bot's own comes back, or when the user moves the bot to another agent or login profile (its next message carries a recap: [agent fallbacks](../features/agent-fallback.md)); a move to another folder, or a switch of model on a bot or thread whose actor holds a session, carries the same recap with no line.
- **Failed session reopens**: if setup fails after a session loads or resumes, the host reads buffered work updates before closing it. Reported work or an automatic reply from that exact session delays the close, but the session still can't take a turn. If the host can't close it, it defers stopping the agent while it has reported background work, detected detached work on macOS or Linux, or a [detected dev server](../features/dev-servers.md#what-a-bot-leaves-running) on Windows. The Windows check can't distinguish unreported, non-listening jobs (such as builds) from the agent's own helpers.
- **Rewind**: the user takes a bot's own chat (or a task's thread they may write to, never a group) back to one of their messages (`rewind`, `agent::bot::rewind`): it and every later entry are marked `removed` + `rewound` and re-emitted, so every client drops them through the usual upsert (no client-side deletion), the session is let go, and the next message opens a new one with a size-capped recap told as a rewind (`Change::Rewind`); with `folder` the bot's own folder goes back to the version its turn started from. What left the chat stays: [rewind](../features/rewind.md).
- **Agent fallbacks**: when the bot's agent can't answer (out of usage, rate limited, signed out, won't start), the next agent in its list carries the same turn on, told what the last one did; each agent keeps its own session, parked while another answers, and agents rest computer-wide until they recover: [docs/features/agent-fallback.md](../features/agent-fallback.md).
- **Agent processes**: a bot's agent starts on its first message and keeps its sessions loaded between messages. A session unused for the agent's idle stop is closed (agents with `session/close`; a routine run's session as soon as the run ends), and once all of them are idle the agent stops with everything it started, as it does right after a routine run when no other session is open; the next message starts it again and reopens the session (`agent/bot/lifecycle.rs`). A routine run's session the agent can't close (Cursor has no `session/close`, or the close failed) goes with the agent instead: it stops as soon as nothing runs or waits, even with the bot's own chat open, and that chat reopens its session on its next turn; otherwise every run would keep a set of MCP servers until the bot sat idle, which a bot on a short schedule never does. The idle stop counts from each session's last turn's end (a compaction turn doesn't count), or from when work the agent reported running in the background last ended, if later, and follows the bot's prompt cache ([idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)): a bot's own agent whose reopened session reads the provider's cache (Claude, `Adapter::resume_reads_cache`) stops after 10 minutes, since the cache, not the process, carries the next message; any other bot's own agent stops 5 minutes past its session's cache TTL where that is exact or learned from turns (its lower bound, `codync_mem::cache_ttl`, [live TTL](../plans/cold-rebase.md#live-ttl)), and after 30 minutes when it is only a provider's minimum or unknown; a thread's agent keeps 30 minutes, though its task's end usually stops it first; a working thread with nothing running or waiting is asked for its report as soon as that happens, not at its stop, and one found at its stop in no phase is asked too instead of stopped ([phases](../features/work.md#phases-and-whose-move-it-is)). An agent whose chat still has an idle compaction ahead ([context and memory](../features/context-and-memory.md): over 100k on a cache kept at least 30 minutes, five minutes before its lower bound ends) waits past its stop for it, then stops; the compaction runs only in the agent still running, never in one started again or replacing an adopted one (`tend_idle`, `idle_compaction_ahead`). An agent the next host adopts ([agent shim](agent-shim.md)) keeps its last turn's end, so a host restart doesn't give it a new wait. Nothing is released mid-turn or while a queue, approval or request waits, nor while the agent reports work still running in the background ([work](../features/work.md#background-work-its-agent-reports)). On macOS and Linux an agent leads a session of its own, and stopping it ends every process group in that session, so an MCP server in a group of its own (Codex starts each one so) stops with it (`crates/agent/src/process.rs`). Agents that can't reopen sessions stay, and so do agents with something running detached in a session of its own, like a dev server from Claude Code's shell tool (stopping the agent would orphan it); MCP servers don't count, even in a process group of their own as Codex starts them, and neither does a session the agent's own program or one of Codync's MCP servers leads, with what runs in it, or a process the agent's program starts to lead a session of its own, without what that one starts (Codync's own adapter, `codync-host agent-native`, starts each session's `claude` or `codex` that way: that session, with all it holds, is the agent itself) (OpenCode 2.x starts its engine, `opencode serve --stdio`, each MCP server and its terminal daemon, `opencode-pty daemon`, that way; they end with the agent). A background command from OpenCode's shell tool runs under that daemon and still holds the agent. A shell or an interpreter as the agent's program (`node`) exempts nothing, and what an MCP server from the user's own agent config starts still holds the agent. Codync's Codex adapter runs each session on a `codex app-server` of its own ([native adapters](native-adapters.md)), so closing a session stops its MCP servers with it. Windows has no sessions to tell a dev server from an MCP server, so there the agent's job is checked instead: anything that isn't the agent or Codync's MCP servers holds it, which also keeps an agent with an MCP server from the user's own config or a shell it keeps open, and one with no MCP server left, whose own last process can't be told from a dev server (`agent/bot/background_work.rs`). A dev server the bot starts with `start_dev_server` belongs to the host and doesn't hold the agent ([dev servers](../features/dev-servers.md)). Before a turn on a session an OpenCode 2.x agent already holds, the host checks that one of Codync's MCP servers still runs under it, once it has seen them there: OpenCode drops them after an idle hour, and none left stops the agent and reopens the session in a new process, unless (macOS, Linux) it runs something detached, which keeps it without them until that work ends (`agent/bot/session.rs`, [OpenCode](../upstream-agents/opencode.md)).
- **Group chats and replies** are host features every client drives through the same methods (`send` with `replyTo`, `createBot {kind: group}`); clients never route, parse mentions or build quotes themselves. A group is a roster row whose members answer from a chat of theirs in that group, beside their own chat and outside their box (Grok Bot's room turns); a member speaks up there by itself when work or a follow-up it started there comes back; a reply stays in its chat and session, its quote read before its text: [docs/features/groups-and-replies.md](../features/groups-and-replies.md).
- **A session that fails** with an internal error its agent gives no category (JSON-RPC `-32603` without `data.errorKind`) is closed right after the turn, when the agent can close and reopen sessions: Claude's adapter otherwise answers every later prompt on it with "The Claude Agent session has ended". The next message reopens it and the conversation carries on (`acp::may_end_session`).
- **Lead bot**: the host makes the first one per computer (`chat/lead.rs`), and the user may pick another (`setLead`) or delete it; on top of every roster, never hidden; its instructions ask for initiative, the *Check in* routine made with the first runs twice a day, and it opens a call with a turn of its own (`Cmd::Prompt`, no user message): [docs/features/lead-bot.md](../features/lead-bot.md).
- **Follow-ups**: a bot sets itself one later turn in the chat it is in (`follow_up` on the `routines` MCP server: its own chat, or its chat in a group), to look at something again; when it is due the host starts that turn in that chat's session with the bot's note, and `(pass)` keeps it silent. Routines are the user's standing work, done by a thread of the bot away from the chat, each with a progress note its next run reads: [follow-ups](../features/follow-ups.md), [routines](../features/routines.md#progress-note).
- **Work**: a bot hands long work to threads of its own through its event box, so its chat keeps answering; how the chat, its threads, the box, seats, locks and reports fit together is [below](#bots-threads-and-work), every rule in [docs/features/work.md](../features/work.md).
- Bot collaboration: built-in `team` MCP (`chat/team.rs`) lists visible bots and sends one a request (`message_bot`), in [the two bots' conversation](../features/groups-and-replies.md#two-bots-conversations), a group of just them (`chat/team/conversation.rs`) where the recipient answers from its chat there; nothing waits, and the reply comes back to the sender as a turn of its own where it asked. The user reads and writes there too. Native subagents stay with the harness. Talk between sessions goes only through Codync: an agent's own messaging between separate sessions of the computer (Claude Code's, Qwen Code's) is closed in every session of a bot's unless the user allows it in the bot's Limits; threads without a bot keep it ([the agent's own session messaging](../features/bot-collaboration.md#the-agents-own-session-messaging)). See [docs/features/bot-collaboration.md](../features/bot-collaboration.md).
- **Talking between bots and threads is asynchronous**: a tool one agent (a bot's chat, a thread, an outside session) uses to reach another hands its words over and returns at once; what comes back (a task's report, a `message_bot` reply, the answer to `tell_thread`'s `reply`, from the chat or from [another thread](../features/work.md#threads-talking-to-each-other)) arrives later as a turn of its own in the asker's chat, never as the call's result. A call that waits on another agent holds its caller's turn, and so the chat the user is waiting on, for as long as the other side takes. So every new tool or protocol between agents is asynchronous by default, and one that waits says where it is defined why it must, how long it waits and what it returns when the wait runs out. A question to the user or to the chat is asynchronous too: `request_decision` puts its card up and returns, and the user's choice comes as the asker's next message; a thread's `ask_chat` hands its question to the chat and returns, and the chat's `answer_thread` comes as the thread's next message. A thread whose turn ends while its card or question is open waits for the answer (its task isn't over), and goes on with it in a turn of its own ([work](../features/work.md#asking-and-sharing-from-a-thread)). The exceptions, which wait on purpose: approval cards (`start_dev_server`, Manage's `create_bot` and `update_bot`, `save_workflow` and `run_workflow`), which must hold the action until the user allows it (270 s, under Codex's 300 s tool timeout; then nothing changes); the computer lock, a local resource (two minutes); an agent's own question over its protocol (ACP `elicitation/create`), whose request the agent itself keeps open until the card is answered or its turn ends; and the long polls of outside apps that nothing can wake, `thread_wait` and `check_inbox` (at most 50 s, 8 s over the cloud; then they return what they have and are called again).
- **Brakes**: anything Codync does on its own to keep usage or work from running away (slowing down, pausing, refusing) is off by default, sits in the bot's Settings under **Limits** (a group's in the group's, the session wake-up limit on the Network page) and is adjustable (a switch and the number it acts at): [usage brakes](../features/usage-limits.md#usage-brakes), with the limits that aren't brakes.
- **Context & memory**: instruction snapshot frozen for the whole session, compactions included (Claude gets it as a system prompt; what a summary may drop is sent again), profile edits, paragraphs a frozen prompt predates, memory changes (one line naming the files), connectors and computers as warm patches (`<warm_patch kind="…">`) with the next message, a stopped agent's warm reopen with the servers its session opened with, memory in the host (a layer shared by all bots and one per bot, written by the user, the bots' tools and dreaming), busy-time messages folded into one turn or steered into the running one, interrupted turns resumed: [docs/features/context-and-memory.md](../features/context-and-memory.md).
- **Prompt text**: what the host puts in a model's prompt (a session's instructions, notes, a message's id, briefs, reports, replies, rooms, handoffs) is XML tags around ordinary Markdown, built by `host/src/prompt`, outside words escaped so they can't close their tag or pass for Codync's: [prompt format](prompt-format.md).
- **Chat shows only**: user messages, the bot's messages (`data.final`: each `send_message` call from the built-in `chat` MCP, Grok Bot's way, also between turns from work the agent goes on with in the background, into the bot's own chat with a *done* alert, unless the user stopped its last turn; a turn that sent none falls back to its last text, unless it reacted to the user's message instead or passed), permission cards, notices. Nothing streams into a bubble; narration, thoughts, tool calls, plans are trace entries (Full conversation sheet; with [Show thinking details](../features/chat-messages.md#while-it-works) on (Settings › Chat), the live activity also unfolds the running turn's steps, without the bot's `bookkeeping` tool calls): [docs/features/chat-messages.md](../features/chat-messages.md).

## Bots, threads and work

The one map of how a bot's chat, its threads and the rest of what runs for it fit together. Each rule, the wire and
the tests are in [work](../features/work.md); the words (bot, chat, coordinator, task, brief, thread, worker, report,
event box) are the [Names](file-structure.md#names) table's.

When detached work ends during an independent reply, its report stays pending for the task's current attempt. The
actor asks for it once the thread is free and any waiting user message has been handled.
The host's `thread_background` completion sets `report_deferred_by_independent_reply` when a newly queued and already
due report would be requested without an independent reply. A saved user message waiting for its turn takes priority.

```text
                         bot (BotConfig)
 user ──── send ───────▶ chat: actor + agent + main session ──▶ messages, cards, alerts
                           │ add_task                 ▲
                           ▼                          │ report (Cmd::TaskReport), one turn
 routine run ─────────▶ event box (kv work.<bot>) ────┤
                           │ dispatcher: maxThreads seats
                           ▼                          │
 startThread / MCP ────▶ threads: thread bots, each its own actor + agent + session
```

**What runs an agent.** Everything that does is a bot row with an actor (`agent/bot/`), its own agent process and
sessions, so a turn anywhere is keyed by a bot id:

- **The chat**: the user's conversation with the bot. Its agent, the **coordinator**, works in the main session: it
  plans, hands work on and tells the user what came of it.
- **A thread** (`BotConfig::thread_of`, id `thread-<uuid>`) and its agent, the **worker**: started for a task, its config copied from the bot
  (agent, approvals, computer use, Manage the team) and kept in step with it (`work::bot_changed`); in
  [Thread settings](../features/work.md#thread-settings) it runs the bot's threads' agent instead. Its session is new and
  told its task, never a fork of the chat's ([how it begins](../features/work.md#how-a-threads-session-begins)). It
  works one task per turn, may go on to a task that follows (`after`) in the same session, and ends when nothing is
  left; its transcript stays. No client lists it as a bot.
- **A group chat** (`chat/group/chats.rs`, id `groupchat-<group>.<bot>`, `BotConfig::is_group_chat`): the bot's chat
  in one group, one per member and group, answering that group's room turns. It is another chat of the bot's, with
  its own chat's tools, rules and instructions (`message_bot` aside, except in a two-bot conversation: a room talks by @-mention; its messages, files
  and artifact cards post in the room), and outside the
  box: no task, no seat ([groups](../features/groups-and-replies.md)). In a two-bot conversation its session
  [begins as a fork of the chat's](../features/bot-collaboration.md#how-a-conversations-session-begins). Its work tools act on the bot's one box; a task
  it adds reports back to it, and the bot tells the room ([starting work from a group](../features/groups-and-replies.md#starting-work-from-a-group)).
  Threads and group chats are the bot's side rows (`store::is_side_id`), which no client lists as a bot.
- **The box of threads without a bot** (`chat/work/plain.rs`): one hidden bot per computer whose threads run an
  agent with nothing of Codync's ([threads without a bot](../features/work.md#threads-without-a-bot)).

**Where a task comes from** (`Source` in `chat/work/tasks.rs`):

| Source | Waits for a seat | Its result | The user may write to its thread |
| --- | --- | --- | --- |
| The bot (`add_task`, from its own chat or its chat in a group) | Yes | A report, which becomes a turn of the chat that added it (`Task::chat`: its own, or its chat in that group, where it speaks up; its own when it left the group) | Yes |
| A routine's run | Yes | The routine's message in the chat, with no turn of the bot's | No: read only |
| The user (`startThread`) | No: starts at once | Stays in the thread | Yes |
| An outside app over [MCP](../features/mcp-access.md) (`chat/work/external.rs`) | No: a user's thread, marked `startedBy`, its turns held to the app's level (`work::access_of`) | Read by the app (`thread_read`, `thread_wait`), reported nowhere | Yes |

Another bot's `message_bot` request is not a task: it is a turn of the recipient's chat in their conversation, and
what that turn hands to `add_task` is a task of the first row.

The bot sees and steers only its own work (its tasks and runs: `work_status`, `recall_task`,
`steer_task`, `tell_thread`); a thread the user or an app started is not its.

**Seats.** **Threads at once** (`maxThreads`: 1 to 99, or Unlimited, the default) is a per-bot ceiling on the bot's own work;
the computer has none. The dispatcher (`dispatch::standings`, one pure function, run whenever the box or a thread
changes) starts a task that follows one that ended in that thread first, then the rest in order, while a seat is
free, the bot's own turn is over (not for a task from a group chat or a conversation), and the agent is not near its usage limit for a bot that slows down there (near it, one thread at a time); the
rest wait with a reason on the wire (`wait`). A thread waiting on the user keeps its seat, and a task that follows
goes on in its idle thread only when a seat is free: only a message the user writes to an ended thread, or a lowered ceiling, can leave the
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
answer, [another thread's](../features/work.md#threads-talking-to-each-other), a resend) or `settling` (nothing runs or waits: the host asked it for its report once, with a 15-minute
deadline) ([phases](../features/work.md#phases-and-whose-move-it-is)). A thread whose turn ends while work it started
still runs has not finished: its task waits on that work, and once it ends the thread reports. Claude's adapter
reports such work itself; when it ends, the agent's own turn becomes the thread's turn
(`AgentTurn::Own`) or joins the one running (`AgentTurn::Joined`), and its end ends the task's round
([background work](../features/work.md#background-work-left-running)). If the last reported job ends during a
separate workflow step that fails to reopen, the task stays working and its report request waits for that turn
to clear. "Joined" elsewhere means a steered message taken into the running turn
(`Steer::Joined`, [context and memory](../features/context-and-memory.md)).

**Talking to a thread.** The user writes to a thread of their own or of the bot's own task as to a chat: queued
while its turn runs, Send now, and a message to an ended task reopens it. They can also switch the model, agent or login it
runs on (`setThreadModel`, [a thread's model](../features/work.md#a-threads-model)) and its permissions, Fast mode and compaction (`setThreadOptions`, [a thread's permissions](../features/work.md#a-threads-permissions-fast-mode-and-compaction)), and see the GitHub pull request it is tied to (`work[].pr`, looked up with the user's own
`gh`). Ended threads leave the box for the archive after a week and are deleted as the computer's
`threadKeepDays` says (30 days after they last ended by default) ([older threads](../features/work.md#older-threads)).

**Shared resources.** The chat and the bot's threads may all have computer use and Manage the team, so two locks
keep them apart: the **computer lock** (`screen/lock.rs`, one per computer: one session's turn uses the computer
at a time, from its first `computer` call until that turn ends or waits on the user, a `computer` call still
running keeping it until that call ends; others wait up to two minutes) and the **team lock** (`chat/manage/writes.rs`, one per computer: a change to the team is checked against
what its approval card showed, at the moment it is written)
([computer use](../features/computer-use.md), [team management](../features/bot-collaboration.md#team-management)).

**Not threads.** A [follow-up](../features/follow-ups.md) is one later turn the bot sets for itself in its own chat
(never to wait on its own tasks: their reports come by themselves). A [`/side` question](../features/marketplace.md#commands)
is answered by a throwaway agent from a snapshot of the chat (`chat/side.rs`: the bot's own permission mode, inside the
OS sandbox read only, its requests on approval cards the user answers; none where no sandbox holds the agent), outside
every session. A [group](../features/groups-and-replies.md) has no agent of its own.
