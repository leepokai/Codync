# Agents that outlive a host restart

A bot's agent runs under a **shim**, so a host that stops in the middle of a turn (an update, a reinstall, a
restart while developing Codync with Codync) doesn't stop the agent: it keeps working, and the next host takes the
turn over where it is. This is containerd's shim applied to ACP: a small process holds the agent's stdio, and the host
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
  last one; a shim still running it keeps it until it ends.
- `CODYNC_AGENT_SHIMS=off` starts agents without shims (the host test suite's default).
- macOS and Linux only. Windows keeps the agent as the host's child, and a restart resumes the turn as before.

Sockets go in `<data dir>/shims`, so a Dev or sandbox host never reaches another's agents; a data folder too deep for
a socket path uses `codync-shims-<hash>` in the user's runtime or temporary folder instead.

## The protocol

One JSON object per line (`shim::ToShim`, `shim::FromShim`).

- The shim numbers every line the agent writes and holds what the host hasn't confirmed: the host confirms what it
  handled every 300 ms (`Ack { ack }`, sent when it moved on), so an attached shim holds only the last moment's
  lines. An `ack` lower than one already given changes nothing. `Attach { ack }` replays what came after `ack`;
  before it, `Hello` gives the agent's pid, the next JSON-RPC id the host may use, and the
  host's requests whose answer it hasn't read.
- The agent's requests that no host answered (a permission card) are sent again to every host that attaches, until
  one answers. The shim puts back what the agent said of a tool call before into each tool call update and
  permission request it holds (`acp::calls`), so a host that never read the call's start still shows its kind and
  diff.
- **Only `Detach { ack }` leaves the agent running.** A connection that ends any other way (the host crashed, or
  dropped the agent) stops it, so a crash never leaves an agent behind and the next host resumes the turn as before.
- A write to a host that fails as it closes reads what the host sent last first: a `Detach` still unread leaves the
  agent running.
- A detached shim waits `UNATTENDED` (10 minutes) for a host to attach again, then stops its agent. An agent that ends
  while no host is attached is reported to the next one that attaches within that time.
- `Kill` stops the agent and its tree, then the shim exits and removes its socket.

## Leaving a turn and taking it over

`agent/bot/adopt.rs`:

- **As the host stops** (`leave_running`): a turn the next host would resume anyway (`resumes()`, marked in flight)
  is left running when nothing tying it to this process would be lost: no routine run, compaction, joined steer or
  turn of the agent's own, no switch waiting for the turn to end (`restart_after_turn`: another agent, model or
  folder, or a stale process that can't reopen its session), and no keeper grants. The actor flushes what it streamed, detaches (`ack`: the line before
  the first message still unread in its inbox) and saves a record (`agent.kept.<bot>` in kv) with the socket, the
  turn's `session/prompt` id and its number in the chat (messages queued meanwhile hold the ones after it), the
  `initialize` answer, the scoped-mode state its servers were made under, the login profile it runs on (held again by the next host, so it isn't removed under the
  agent) and what the turn has shown so far (tool entries, plan, sent
  messages, the text it was streaming, which the next chunk goes on). A turn whose prompt was answered already isn't
  left: it ends here. The record is written after the detach; a failed save stops the agent.
- **As the next host starts** (`Adoptions::restore`, before any actor): records are read, and every shim none of them
  names is stopped, waited for before any actor starts. A record stays in kv until its actor takes it, so a kept turn counts as resumable however long
  it has run (`inflight::resumable`; cut-off turns older than an hour are otherwise dropped), for the bot and for its
  task's thread alike. A bot's actor then takes its record (`take_over`): it attaches, waits on the same
  `session/prompt` answer, and the turn goes on with what the agent says next (a thread's task finishes and reports
  once, as if nothing happened). Its next turn starts a fresh process
  (`restart_before_turn`), set up and loaded by this host.
- Anything that can't be taken over (another agent now, scoped agent access turned on or off since the agent started
  or unreadable (the record names the mode its servers were made under), the shim gone, a record no actor claims within 2 minutes)
  stops the kept agent **before** the turn is resumed the old way (`resume_interrupted`), so no session ever has two
  agents.

Codync's own MCP servers (`codync-host mcp …`, started by the agent) wait up to two minutes for a host that isn't
listening before a call fails (`mcp::host_call`), so a tool call made during the restart lands on the new host.

`turn_kept` (analytics) counts each turn left (`left`), taken over (`adopted`) or not (`failed`, with why), and
a host whose bots' agents run without shims (`unavailable`).

`codync-host uninstall` stops every kept agent. `codync-host stop` doesn't: an update stops the host that way, so a
working bot's agent goes on until a host is back, or for `UNATTENDED` after it.

## Tests

`cargo test -p codync-agent shim` (the shim and its protocol) and `host/tests/agent_kept_e2e.rs` (a real host
restarted mid-turn, two hours in, the reply it was streaming going on in the same message, a permission asked again
through two restarts, a crash that resumes as before, a record for another agent or one that can't be read stopping
the kept agent before the turn resumes, a message queued meanwhile leaving the taken-over turn its number, a
switch waiting for the turn to end stopping the agent with the host), `agent::shim`'s unit tests (the executable's copy, the sockets' folder),
`mcp`'s `host_call` tests, plus
`work_e2e`'s `a_task_its_agent_keeps_working_on_across_a_host_restart_reports_once`.

Not carried over: the host's dev servers stop with it, as before; the agent sees them gone.
