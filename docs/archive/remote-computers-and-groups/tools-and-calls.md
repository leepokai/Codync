---
description: Read when you ask what a bot was to get on another computer, which other ways were turned down, why the `remote` tools never change with a grant, or why they go over calls of codync-network.
---

# The tools, and how their calls travel

Part of the plan for [work on other computers, and groups across computers](../remote-computers-and-groups.md), as it was approved on 2026-12-19: "today" is that day, and line numbers are from commit `194c574b1`. What stands today is on [remote computers](../../features/remote-computers.md), which wins where this page differs.

## Contents

- [Words](#words)
- [A.1 What the bot gets](#a1-what-the-bot-gets)
- [A.2 Transport: a call on codync-network](#a2-transport-a-call-on-codync-network)

## Words

- **Home computer**: the computer a bot lives on. Its agent, sign-ins, keys, instructions, memory, skills, routines
  and connectors stay there.
- **Remote computer**: another computer in one of the home computer's networks, running only the Codync host (the
  desktop app can install one over SSH: [using a Linux VPS](../../architecture/connections.md#using-a-linux-vps)).
- **Remote folder**: `{computer, path}` on a remote computer, written `vps:/srv/app` wherever a person or the model
  reads it (`computer` is the name the
  network shows, `vps.home` when the name is in several networks, as for bots).
- **Remote grant**: what a remote computer lets one bot of another computer do on it (files, shell, screen), kept on
  the remote.

## A.1 What the bot gets

**Decided**: the bot and its agent stay on the home computer. The agent keeps every built-in tool it has (they work
on the home computer, in the bot's own folder), launched exactly as today. Codync adds one more built-in MCP server,
`remote`, the same way it adds `chat`, `memory` or `computer` (`BUILTIN_SERVERS`, `host/src/mcp.rs:31`;
`Actor::mcp_servers`, `host/src/agent/bot/session.rs:121`). Every agent that takes Codync's MCP servers gets it, with
no per-agent handling, no adapter or launch change. One bot can then work on both computers in the same turn.

Rejected, briefly:

| Option | Why not |
|---|---|
| A. The agent on the home computer runs `ssh host -- cmd` in its own shell | its file tools still read the home disk; every agent edits files with them |
| B. Move or copy the bot (bot import) | the copy's instructions, memory and skills diverge; this is the pain the feature removes |
| C. Start the agent on the remote (`ssh … launcher claude`) | the agent has to be installed and signed in on every remote; keys live there |
| D′. D with the agent's built-in tools turned off | superseded (2026-12-19): agents differ in whether and how they can turn them off, so it needs per-agent handling, and the bot loses its home computer |

**Decided** (2026-12-19): one bot may be granted several computers, so **every remote tool takes an explicit
`computer`** naming which one, and `remote_computers` lists the computers it may use.

**Decided** (2026-12-19, for the prompt cache: the user turns computers on and off mid-session, and the
tool set is large): **everything about remote computers is append-only for the agent's context.**

- The `remote` server's tools and their descriptions are **fixed**: the same for every bot, no computer's name or
  grant inside a description ("On another computer named by `computer`: …"), never a `tools/list_changed`. Grants are
  checked when a tool is called (refused with what `remote_computers` would say), never by hiding tools.
- The server's presence doesn't depend on a grant (a server added mid-session needs a new session): it is mounted
  for **every bot while this computer is in a codync-network with at least one other computer**, so turning a
  computer on or off never changes a session's servers.
- Grant and online changes reach the agent only as a note appended at the **start of its next turn**
  (a warm patch, [A.8](on-the-other-computer.md#a8-keeping-the-two-computers-apart)), never by rewriting the system prompt or an
  earlier block; the session-start `<computers>` block stays as it was.
- The tools stay **deferrable**: no `_meta {"anthropic/alwaysLoad": true}`, so Claude Code keeps them behind its tool
  search; the `<computers>` blocks name the tools, so a deferring agent knows to search for them. `remote_screen_tools`
  is folded into `remote_screen` (no `tool` lists them), leaving 10 tools; `remote_job` stays its own (a job's output and
  stop read clearer apart from running a command).

| Tool | Needs grant | Does |
|---|---|---|
| `remote_computers {}` | — | every computer this bot may use: name, online or away (and since when), its grants (`files`, `shell`, `screen`), its granted folders, its OS, whether its screen can be used now (`computerUse`) |
| `remote_read {computer, path, offset?, limit?}` | files | a text file's lines (2,000 by default, numbered), an image as image content, else the file's size and type |
| `remote_write {computer, path, content}` | files | writes the whole file (atomically: temp file, then rename) |
| `remote_edit {computer, path, old, new, replaceAll?}` | files | replaces one exact match (or all), refusing an ambiguous one |
| `remote_glob {computer, pattern, path}` | files | matching paths, newest first, `.gitignore` respected |
| `remote_grep {computer, pattern, path, glob?, context?, mode?}` | files | ripgrep-style search, run on the remote (the `ignore` and `grep` crates, no binary needed there) |
| `remote_bash {computer, command, cwd, timeout?, background?}` | shell | runs a command in the remote's shell (`crates/agent/src/shell.rs`'s choice per OS); `background` returns a job id |
| `remote_job {computer, id, action: output\|stop}` | shell | a background job's new output, or stops it |
| `remote_copy {from: {computer?, path}, to: {computer?, path}}` | files | copies a file or folder between the home computer (no `computer`) and a remote one, or between two remotes |
| `remote_screen {computer, tool?, args?}` | screen | the remote's own computer-use tools (A.5): with no `tool`, lists them |

A missing or unknown `computer` is refused with the list `remote_computers` would give.

Tool annotations say which tools only read (`readOnlyHint`) and which destroy (`destructiveHint`), so an agent that
uses them asks accordingly (which agents read the hints is unverified; nothing depends on it).

**Checked in phase 0** (2026-12-19, from the code and [upstream agents](../../upstream-agents/README.md)): every agent
is handed the servers the same way (ACP `mcpServers`, stdio). Claude Code (`--mcp-config`), Codex (`mcp_servers`) and
Pi (0.99+, through its launcher) load them by name; Grok Build, Hermes and OpenCode only through their own tool search
or Code Mode; Antigravity through its `call_mcp_tool`; Gemini CLI not in an untrusted folder; Cline never; Cursor,
Copilot and Amp unknown. An agent that doesn't load them simply gets no remote tools, as it gets no computer use
today. The mid-session note is the cold-rebase plan's **warm patch** (`Tag::WarmPatch`, `kind="computers"`).

## A.2 Transport: a call on codync-network

The network is the only host-to-host relationship ([connections](../../architecture/connections.md#relationships):
"Network is the only host-to-host relationship"), so the tools go home host → network → remote host. No SSH from host
to host: the desktop app's SSH list stays the app's ([connections](../../architecture/connections.md#relationships)).

What the network carries today doesn't fit: the wire has three requests, `Join`, `Hello` and `Deliver`
(`host/crates/network/src/wire.rs:130-145`), a letter body is at most 64 KiB and a frame 1 MiB (`wire.rs:15,22`), and
the design says **"Letters, not calls: the sender goes on at once and the reply arrives as a new turn"**
([design](../../design/codync-network.md#letters-quiet-by-design)). A tool call has to wait for its result, and a
screenshot or a file is bigger than a letter.

**Built** (A1, as [remote computers](../../features/remote-computers.md#calls) describes; differences below and in the
[answered decisions](../remote-computers-and-groups.md#decided)): a second kind of traffic beside letters, **calls**, in the crate:

- `Request::Call {id, caller: {agent, session}, op, args}` opens its own bidirectional QUIC stream on the connection
  the two computers already keep. The answer is a sequence of frames (`Response::Chunk {seq, data}` … then
  `Response::Done {result}` or `Response::Failed {reason}`), each frame within the 1 MiB `MAX_FRAME`, so a 30 MB file or
  a 3 MB screenshot travels as chunks with a running SHA-256 checked at the end. `Request::Cancel {id}` stops one.
- The crate only carries them: it checks the caller is a roster member (as `Deliver` does, `node/inbound.rs:69-75`)
  and hands the call to the host with the caller's **authenticated** computer (its endpoint's roster entry, never a
  field of the body). `caller.agent` and `caller.session` are what the home host says; the remote can't check them,
  so a grant to one bot is only as strict as that computer is honest ([A.3](grant-and-computer-tab.md#a3-the-grant-on-the-remote-computer)).
- No outbox, no hop count, no budget of letters: a call to a computer that is away fails after one try (within 24 s,
  [limits](../../features/remote-computers.md#limits)) with "vps is away", and the agent decides what to do.
- A call doesn't start a turn on the remote: nothing runs there but the host's own code for that op.
- The ALPN stays `codync-network/0`; an older remote reads a `Call` it doesn't know and closes the stream with no
  answer (checked in phase 0), which the home host shows as "too old" (`CallError::TooOld`).

This reverses a recorded design decision for one purpose (tools, not agents), as recorded in
[decision 1](../remote-computers-and-groups.md#decided). The crate's version gets a minor bump.

On the home host, the `remote` MCP server is a stdio process like the others (`codync-host mcp remote --bot <id>`),
forwarding to a new local method `remoteCall` (loopback only, `devices::permit`), which checks that the computer is
on for this bot (its last known grant), then makes the call; the remote checks the grant again. Its timeout is the op's (`remote_bash`'s
`timeout`, at most 10 minutes) plus a margin, set per op in `mcp.rs` beside `computerCall`'s.
