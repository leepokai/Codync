# Agents that outlive a host restart

A bot's agent runs under a **shim**, so a host that stops (an update, a reinstall, a restart while developing Codync
with Codync, and also a crash, a watchdog abort or `kill -9`) doesn't stop the agent: mid-turn it keeps working, idle it keeps what it runs in the background (a
command started with Claude Code's `run_in_background`, a dev server), and the next host takes it over where it is. This is containerd's shim applied to ACP: a small process holds the agent's stdio, and the host
that drives it can come and go.

## Process model

```
codync-host serve ──socket──▶ codync-host agent-shim <socket> ──stdio──▶ agent (Claude Code, Codex, …)
```

- `codync_agent::shim` (`host/crates/agent/src/shim.rs`, `shim/serve.rs`) is the shim: started by the host with the
  agent's command, folder and environment on its stdin (keys never reach a command line). It starts the agent as
  `Acp::spawn` would (its own session, the whole process tree owned), binds a Unix socket and serves one host at a
  time.
- The shim runs in a session of its own (`setsid`), so launchd stopping the host's job leaves it running. A Linux host
  started by systemd puts it in a scope of its own (`systemd-run --user --scope`), as stopping the service ends
  everything in the service's cgroup.
- `Acp::spawn_shimmed` / `Acp::attach` / `Acp::detach` (`acp/shimmed.rs`) are the host side: the same `Acp` as
  before, writing to the shim's socket instead of a pipe. Without a working shim (the binary can't start, a socket
  path too long), the agent starts as before.
- Only bots' agents run under shims (`agent/bot/launch.rs`, `codync-host serve` only); sign-in checks, model lists
  and usage reads start theirs directly.
- The shim runs a copy of the host's executable (`<data dir>/shim/codync-host-<size>-<mtime>`, made once per build),
  so an install that replaces or overwrites `codync-host` never touches a running shim. A new build's copy replaces the
  last one; a shim still running it keeps it until it ends. The host runs the copy once (`--version`) before any
  agent starts: macOS checks a new executable the first time it runs, which on a busy Mac outlasted the 15 s a shim
  has to answer, so the agents started with the host ran without shims and couldn't outlive the next restart.
- A shim that doesn't answer in time is killed before the host starts the agent itself, so a late one never starts a
  second agent.
- `CODYNC_AGENT_SHIMS=off` starts agents without shims (the host test suite's default).
- macOS and Linux only. Windows keeps the agent as the host's child, and a restart resumes the turn as before.

Sockets go in `<data dir>/shims`, so a Dev or sandbox host never reaches another's agents; a data folder too deep for
a socket path uses `codync-shims-<hash>` in the user's runtime or temporary folder instead.

## The protocol

One JSON object per line (`shim::ToShim`, `shim::FromShim`).

- The shim numbers every line the agent writes and holds what the host hasn't confirmed: the host confirms what it
  handled at checkpoints and every 300 ms if it moved on (`Ack { ack }`), so an attached shim holds only the last
  moment's lines. An `ack` lower than one already given changes nothing. When it keeps an actor row, the host confirms
  a line only once the row records what it did ([below](#the-actor-row-written-as-it-changes)), so after a crash the
  next host replays exactly what the row doesn't hold. `Attach { ack }` replays what came after `ack`; before it,
  `Hello` gives the agent's pid,
  the next JSON-RPC id the host may use, the host's requests whose answer it hasn't read, and `acked`, the last line an
  earlier host confirmed: a row behind it isn't taken over (that host confirmed lines its row doesn't hold). A shim
  from before this field sends none, and is taken over as before.
  Shims that advertise `replay_boundary` end the replay with `ReplayEnd` before sending live output.
  The host reads that frame within the same handshake deadline as `Hello`.
  When taking over from an older shim, the host sends a second `Attach` on the same connection.
  The second `Hello` delimits the first replay, and the host ignores the repeated lines that follow it.
  When the agent already exited, the older shim ends its final replay with `Closed`.
- The agent's requests that no host answered (a permission card, a question) are sent again to every host that
  attaches, until one answers. The leaving host records the cards they wait on (`Kept::cards`); the next host keeps
  them open at start (`expire_pending_but`), and each request the shim sends again comes back to its card
  (`agent/bot/kept_cards.rs`: a permission by its `toolCallId`, a question by its parameters, `data.request`) before
  the bot's mode or a ceiling could answer it, so no second card shows (`card_kept` `bound`). A card no request comes
  back to within 10 s of the take-over, or every one when the agent isn't taken over, expires (`card_kept`
  `expired`). Clients still read `askedAgain` ("Asked again below") from a host before 2.65.0, which made a new card
  beside the old one. Nothing of the agent's own ties an idle agent to its host:
  outside a turn its requests are answered at once (`answer_background`) and a turn's end expires its cards. Codync's
  own approval cards don't either: they are stored actions (`host/src/actions/`, [host handoff
  state](../plans/host-handoff-state.md#approval-cards-as-stored-actions)), rows that outlive the host. One a kept
  agent's call waits on stays open at start (its bridge asks `awaitAction` with the call's `callId` and gets the
  result once the user answers); one whose agent was lost (including a failed take-over) expires; one approved
  but not run runs once; one cut off while it ran is checked by its key, else fails "interrupted by a host restart;
  check before retrying". The shim puts back what the agent said of a tool call before into each tool call update and
  permission request it holds (`acp::calls`), so a host that never read the call's start still shows its kind and
  diff.
- **However the connection ends, the agent stays** ([decision 1](../plans/host-handoff-state.md#decisions)): a
  `Detach`, or a host that crashed, hung until the watchdog aborted it, or was killed. Only `Kill` stops it at once.
  A host that lets an agent go without detaching sends `Kill`: `Acp`'s link does as it is dropped (a panic in a bot's
  actor too), unless the shim already said the agent ended.
- A write to a host that fails as it closes reads what the host sent last first: a `Kill` still unread stops the
  agent, an `Ack` still unread counts.
- A shim with no host waits `UNATTENDED` (10 minutes) for one to attach again, then stops its agent (and the next
  host resumes the turn the old way). An agent that ends while no host is attached is reported to the next one that
  attaches within that time.
- One host at a time: a newer connection replaces the one before it, and the data folder's lock
  (`service::lock_host`) keeps a second host from starting beside one that is hung but alive.
- `Kill` stops the agent and its tree, then the shim exits and removes its socket.

## No agent left behind

Claude Code and Codex run in a session of their own under Codync's adapter (`codync-host agent-native`), so killing the
adapter's tree never reached them. On 2026-12-17 a Mac at a load of about 700 restarted its host three times, and three
`claude` processes went on in their worktrees, two of them beside the agent the next host had started on the same
session. What holds now:

- **The record.** `<data dir>/shims/<id>.pids`, beside the socket (`shim/record.rs`), names the shim, the agent it
  runs and each CLI the adapter starts (the shim hands the adapter its path in `CODYNC_AGENT_RECORD`, which goes no
  further). Each is a pid with when it started, so a process that took the pid later is never touched. An agent
  started without a shim (one that couldn't start) has a record too.
- **A whole session is ended, not its leader.** A CLI that exits by itself may leave an MCP server or a command in its
  session; that session is waited for and ended too, as are the sessions the CLI's commands ran in while it still ran at
  the cleanup. A session's id goes to no new process while anything is left in it. For a CLI gone before the cleanup, its
  session may have emptied and its id gone to another program, so it is ended only if something in it started within 10 s
  of the CLI, as its MCP servers do (`AT_START`: pids are given in turn, and all of them don't come round in that time),
  the adapter didn't note it as `ended` (it does once it stopped one) and the system hasn't started again since (`boot`
  on each line).
- **The shim** stops its agent as `Acp::kill` does. When its 10 s run out, the sessions under the adapter are noted too and
  the adapter is killed. However the adapter went (a crash of its own too), what the record still names is ended with it
  (`Process::kill`), and only then does the host learn that the agent is gone. The record goes with it.
- **The next host** goes through every socket and record no kept agent names (`shim::kill`): it waits for a shim still
  stopping its agent (75 s at most, then kills it) and ends what is left. It answers its apps meanwhile; only starting an
  agent waits (`cleared`), for any bot, until all of it is gone. An agent found alive after its shim is reported as
  `orphan_agents_stopped`.
- Whatever is ended this way had its input closed already and gets 5 s to exit by itself first (Claude Code may be saving
  a refreshed sign-in).

Limits: a program an agent detached for good (its parent gone, in a session of its own), or a command in a session of
its own whose CLI was gone before the cleanup, can't be told for the agent's any more and runs on, as after any stop. So
does what is left in such a CLI's session when all of it started more than 10 s after the CLI. An
adapter in the OS sandbox (a plan thread's) can't write the record, as Codync's data folder is read-only there at most:
its CLI is still ended when the adapter runs out of time, but not when the adapter itself is killed or crashes. On
Windows the agent's job ends with the host, so there is no record.

## The actor row, written as it changes

`agent/bot/adopt.rs` `keep_row`. The actor row (`Kept`, `Durable` kind `actor`, version 5) is written while the host
runs, not only as it stops, so the next host takes the agent over however this one ended. Version 1 upgrades with
`running: false` because it only recorded clean stops. Version 2 upgrades with no held Antigravity limit notice or
unrecognized limit flag, and version 3 with no saved session model. Version 4 had no record of the agent's launch
isolation, so a later turn that needs it starts the agent again. Independent replies and pending reports are kept
when present and default to none on rows without them.

- at every flush point (each 300 ms tick, when something changed), when a prompt is sent or a turn finishes (before the
  bot reads as idle, via `sync_row`), and at once when an incoming line or command changes its shape (tie, a tool call,
  a new text segment, a plan, a permission request or question, a sent message: `row_shape`), so few lines are replayed
  after a crash;
- an entry a line makes (reply text, a thought, a tool call, a plan) has an id made of its shim's socket name, line
  number and kind (`Acp::line`), so a line replayed because the host died before the row recorded it finds its entry rather than
  adding a second;
- the shim is told a line was handled only after the row holding its effect is written. Lines are numbered under the
  lock they reach the inbox under, so the row's `ack` is exact;
- a prompt's answer that arrived before the turn's end went through holds back only its own line: earlier updates are
  still recorded and confirmed, while the prompt answer stays held in the shim until `finish_turn` clears the turn;
- while something ties the agent to this host (`shim::Tie`: a stop the agent hasn't answered, a steer, a compaction, a
  turn of the agent's own, a group or workflow turn, a switch, keeper grants, a plan thread's sandbox or one with
  files to restore, a ceiling over an idle agent, a prompt not out yet) there is no row: the next host stops the agent
  as one no row names and resumes its turn the old way if marked. A prompt going out clears the row first and writes
  it back with the prompt's id once sent. A Stop unmarks the turn and deletes the row before the cancel goes out, so
  a stopped turn never comes back after a crash. A pending failed-reopen cleanup also suppresses crash checkpoints:
  its guard is live on this host.
- When the agent goes (stopped, restarted, exited) the row is deleted.

Writes: one row write per tick only while the agent says something (the shim's `ack` moves) or the actor's state
changes, plus one per entry-making line; an idle agent that says nothing writes nothing. Each lookup is by its key.

## Leaving an agent and taking it over

`agent/bot/adopt.rs`. As the host stops, every bot whose agent runs under a shim leaves it running, mid-turn or idle,
unless something below ties it to this process; each one logs `left the agent running for the next host` or
`the agent stops with the host` with `why` (`shim::Tie`, or `unshimmed` / `no_mark` / `not_saved`), which is also
reported (`turn_kept` `failed`, `error`: the same name). An agent that runs without a shim (one didn't start) stops
with the host (`unshimmed`). A plan thread's agent always stops with the host (`sandbox`): it runs in the OS sandbox, which
the next host couldn't verify, nor recover locked files without its launch snapshot. A host never takes over a plan
thread's agent another host left (`plan_thread`: an older one may have run it outside the sandbox), so its turn
resumes only with a new sandboxed start. A plan thread idle while its task still works (on a background subagent) has no
turn to resume: its task ends as cut off by the restart (`work::pick_up`), as any thread's whose agent stopped.

A kept turn held to this computer's own access row isn't taken over if the current row tightens its saved hold
(`row_lowered`). The host stops the kept agent without replaying it and resumes the turn under the stricter hold,
even past the normal cutoff for interrupted turns. A row at Read or Deny (including an unreadable row) caps
affected turns already in progress at Ask and prevents unsent requests between this computer's bots from being sent.

- **Local conversation turns** (`agent/bot/side_turn.rs`): a local `message_bot` request or reply keeps its delivery,
  conversation, hops, read position, start and hold in the actor row only. A host starts these side actors by id,
  then `team::restart` restores the requests they took and skips replies they already read. Only then can a side
  replay agent output. Its rule and floor must still give it the same hold. Otherwise the agent stops before
  the request fails or an undelivered reply goes back to the queue. No ordinary chat resume prompt goes to a side.
- **As the host stops** (`leave_running`): a turn the next host would resume anyway (`resumes()`, marked in flight)
  is left running when nothing tying it to this process would be lost: no routine run, compaction, joined steer or
  turn of the agent's own, no stop the user (or a rewind) asked for that the agent hasn't answered yet (`cancel`: the
  next host wouldn't know of it and would let the turn go on, so the agent stops with this host), no prompt still to go out (`opening`), no switch waiting for the turn to end (`restart_after_turn`: another agent, model or
  folder, or a stale process that can't reopen its session), and no keeper grants. The actor flushes what it streamed, detaches (`ack`: the line before
  the first message still unread in its inbox) and saves a record (the actor row: `Durable` kind `actor` in the `durable` table, `store/durable.rs`) with the socket, the
  turn's `session/prompt` id and its number in the chat (messages queued meanwhile hold the ones after it), the
  `initialize` answer, the login profile it runs on (held again by the next host, so it isn't removed under the
  agent) and what the turn has shown so far (tool entries, plan, sent
  messages, the text it was streaming, which the next chunk goes on). A turn whose prompt was answered already isn't
  left: it ends here. The record is written after the detach; a failed save stops the agent.
- **An idle agent** (no turn runs) is left the same way, in the bot's own session, when nothing waits on this process:
  no request, group or routine turn, network rule's ceiling over the work it goes on with
  (`ceiling`: the ceiling lives in memory, so the next host would answer its requests under the bot's own mode),
  compaction, steer, turn of the agent's own, unanswered stop (`cancel`), session still opening (`opening`), and no
  restart it is due for (`restart_before_turn` / `restart_after_turn`, or a spent session). Its record has no prompt or turn. A thread's idle agent is
  left whenever its task still works (`work::works_on`), else `no_task`: whatever it still runs in the background
  (reported in `runtime.background`, a command beside a server it left listening too, or detached), or nothing, its
  report still to come. The restart is the host's, not the work's end, so what decides whether a turn's end ends the
  task (`waits_on_background`, which lets a server alone end it) doesn't decide this: on 2026-12-03 a thread whose list
  held a command beside a dev server after its workflow dropped off it stopped with the host there, and its task failed
  as cut off. The next host starts that thread's actor for it (`work::pick_up`), and no other idle thread.
- The record carries what the agent reported running in the background (`runtime.background`), with each job's
  session when known, so the next host can still match its reports. An older row with no session stays unscoped:
  the kept agent's turn session need not be the job's. It also carries live independent replies by session and id,
  and a pending report request even if the last job already ended. A replayed reply in the thread's session replaces
  the request; an independent reply defers it until that reply ends. The report keeps its original deadline and task round.
- It also carries the session's modes as the agent listed them, whether the bot's mode was set on it, and its Fast
  mode option (`Kept::modes`, `mode_set`, `fast_option`): the agent lists them only as a session opens, and a taken-over
  session isn't opened again. `bot_mode` names the bot's mode `mode_set` was true of: the next host counts it as set
  only while the bot still works in that mode, so a mode change that didn't reach the actor is set before its next turn. Without them, a bot whose mode isn't one that carries over (Bypass permissions) found
  no modes for the session and its next turn didn't start ("Claude Code doesn't have bypassPermissions"; 2026-12-12, a
  release thread kept with work in the background through two host restarts). A record from an older host that didn't keep
  them doesn't read (its upgrade arm refuses it, `handoff_restore_failed`): the agent is stopped and the turn resumed the
  old way.
- **As the next host starts** (`Adoptions::restore`, before any actor): records are read, and every shim none of them
  names is stopped, waited for before any agent starts ([no agent left behind](#no-agent-left-behind)). A record stays until its actor takes it, so a kept turn counts as resumable however long
  it has run (`inflight::resumable`; cut-off turns older than an hour are otherwise dropped), for the bot and for its
  task's thread alike. A bot's actor then takes its record (`take_over`): it attaches, waits on the same
  `session/prompt` answer, and the turn goes on with what the agent says next (a thread's task finishes and reports
  once, as if nothing happened). An idle record is taken the same way (`take_idle`), with no turn: what the agent
  said meanwhile (a background command's end, a reply, a request) is replayed to this host. The actor applies the
  finite replay before handling commands, timer ticks, or prompt completions. A completed automatic reply that ran
  as a turn of its own is saved before the next reply begins. It can report the task it was already working on,
  but the dispatcher cannot assign the next task to that thread until replay is over. The actor doesn't release the
  link or start another prompt during replay. When idle at the boundary, it applies up to 64 live frames before
  entering the event loop. If that batch leaves a backlog, the handoff takes a snapshot of the frames still
  buffered on the same link and processes them one at a time alongside commands and timer ticks. Ordinary updates
  alone get at most 64 additional frames. At the boundary, the actor also keeps the hold through the latest
  automatic reply start already in that shim's inbox, reading the prefix in order, one frame per actor iteration.
  Ordinary updates don't refill the allowance. Once catch-up ends, dispatch can resume and unread frames return
  to normal live handling.
  The actor saves each completed live reply before handling the next start. A later reply can supply the task's
  report. A reply still running keeps the link and the user's message waits behind it.
- If the actor shuts down during the live handoff, it clears the dispatch hold without running another scheduling
  pass. The adoption report still records what was recovered, but counts a deferred dispatch only if it ran again.
- A turn the user stopped as the host stops loses its in-flight mark, shim or not, so no host resumes what the user
  stopped (`leave_running`).
- Messages the user queued behind a turn stay `queued` across the restart: once the actors run, the next host hands
  each to its bot again, oldest first, behind whatever the bot takes over or resumes (`messages::hand_on_queued`,
  reported as `queued_message_restored`). Only one with nothing to run in (its bot gone, a thread whose task ended) is
  marked failed.
- A taken-over agent's next turn starts a fresh process, set up and loaded by this host (`restart_when_free`), unless
  the agent still runs work in the background then, which a restart would end: that turn goes on in the same agent,
  and the one after checks again.
- Anything that can't be taken over (another agent now, the shim gone, a record no actor claims within 2 minutes, a
  row behind what the shim was told, a record whose agent is tied to the host that wrote it) stops the kept agent
  **before** the turn is resumed the old way (`resume_interrupted`), so no session ever has two agents. A crash takes
  the same path as a clean stop: the row the crashed host last wrote is the record. A row stays until the actor that
  takes it writes its own, so a host that crashes during the take-over leaves it to the next.

Codync's own MCP servers (`codync-host mcp …`, started by the agent) wait up to two minutes for a host that isn't
listening before a call fails (`mcp::host_call`), so a tool call made during the restart lands on the new host.

`turn_kept` (analytics) counts each agent left (`left`), taken over (`adopted`) or not (`failed`, with why in `error`:
an `Unkept` or `shim::Tie` name, see [analytics events](../reference/analytics-events.md)), with `idle` for an agent no
turn ran on (on `left`, `adopted`, and a `failed` as the host stopped) and `task: working` for a thread that stopped
with the host while its task still worked, and a host whose bots' agents run without shims (`unavailable`). The
adoption is reported once, with the recovery flags observed by the time the handoff drains or ends. A replacement
link's replies don't count toward it.

`codync-host uninstall` and `codync-host quit` (the app's full Quit) stop every kept agent. `codync-host stop` doesn't: an update stops the host that way, so a
bot's agent goes on until a host is back, or for `UNATTENDED` after it. Neither does a crash.

Windows has no shim: a crash there stops the agent with the host, and the turn resumes the old way, as before.

## Tests

`cargo test -p codync-agent shim` (the shim and its protocol, an app that crashed coming back to its agent, a record
behind what the shim was told refused) and `host/tests/agent_kept_e2e.rs` (a real host restarted mid-turn, cleanly or
killed, two hours in, the reply it was streaming going on in the same message; a crash in the middle of a streamed
reply with tool calls, every chunk and call showing once; a watchdog abort; six bots taken over after one crash; no
host for longer than the shim waits, which resumes the turn the old way; a permission's card kept through a clean
restart and a crash; a card whose agent is gone after a crash expiring and its turn resuming; a record for another
agent or one that can't be read stopping the kept agent before the turn resumes, a message queued meanwhile leaving the taken-over turn its number, a
switch waiting for the turn to end stopping the agent with the host, an idle agent and the command it runs detached
outliving a restart or a crash and its next turn going on in it, what it asks while no host runs reaching the next one, an idle
agent with nothing in the background starting again before its next turn, a Bypass permissions bot's kept session
taking its next turn in that mode, from a record with its modes or without), `agent::shim`'s unit tests (the executable's copy, the sockets' folder),
`host/tests/orphan_agents_e2e.rs` (Claude Code's and Codex's adapter killed, too slow to stop its agent when its shim is
told to, or killed with the host and the shim: the agent and its command stop, and the turn resumes only then),
`host/tests/handoff_e2e.rs` (a queued message, a stopped turn and Codync's own approval cards, each through a clean
restart and a crash), `mcp`'s `host_call` tests, plus
`work_e2e`'s `a_task_its_agent_keeps_working_on_across_a_host_restart_reports_once`,
`a_thread_waiting_on_a_long_workflow_outlives_its_idle_stop_and_a_host_restart` and
`a_thread_still_waiting_beside_its_server_keeps_its_agent_across_a_host_restart`.

Not carried over: the host's dev servers stop with it, as before; the agent sees them gone.
