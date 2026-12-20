# Working on other computers, and groups across computers

**Status: part A built, part B being built** (2026-12-19): the owner decided to build both and answered the
[decisions](#decisions-for-the-owner). Part A (A1, A2, A3 and every client) is **Built**; its current state is on
[remote computers](../features/remote-computers.md), which wins where this plan differs. Part B is built in its own
thread. Two features, each
built whole or not at all ([AGENTS.md](../../AGENTS.md#clean-code)): **A. Remote computers** (a bot works in a folder,
a shell and on the screen of another of the user's computers without moving there) and **B. Groups across
computers**. Both build on codync-network; B with one copy on the owner also needs A's calls (A.2) for member
computers to read the group, so that part of A1 comes first; otherwise either can be built without the other. Points the owner decided are marked **decided**; the rest is **proposed**, open to change.
[Decisions for the owner](#decisions-for-the-owner) lists what has to be settled before building starts.

The owner's words (2026-12-19): 「D：遠端只裝 host」. Relayed from the owner the same day (paraphrased by the chat that
briefed this plan): remote computer use "when the remote host has granted it"; "do NOT turn off the agent's official
built-in tools … one bot can work on both computers"; "the whole remote-computer feature is just ONE unified set of
new Codync MCP tools, added the same way for every agent"; every remote tool takes an explicit computer; the UI is
bot-centric, in the bot's Computer tab.

Sources of truth this relies on (read them first; this page says only what changes):
[connections](../architecture/connections.md) (Manage over SSH is app ↔ host; the network is the only host-to-host
relationship), [overview](../architecture/overview.md#host-owns-the-logic), [permissions](../architecture/permissions.md),
[codync-network feature](../features/codync-network.md) and [design](../design/codync-network.md),
[requests from other computers](network-request-trust.md), [conversations](../features/conversations.md) (built),
[groups and replies](../features/groups-and-replies.md), [bot collaboration](../features/bot-collaboration.md),
[computer use](../features/computer-use.md), [computer use split](computer-use-split.md) (spike done, not built),
[remote screen](../features/remote-screen.md), [Codync sandbox](../features/codync-sandbox.md),
[MCP access](../features/mcp-access.md), [prompt format](../architecture/prompt-format.md),
[analytics](../features/analytics.md), [compatibility](../reference/compatibility.md). Code read on `dev` at
`194c574b1`: `host/crates/network/src/{wire,types,rules,guard}.rs`, `host/crates/network/src/node/{inbound,outbox,mod}.rs`,
`host/src/network/mod.rs`, `host/src/chat/team/{remote,conversation,restart}.rs`, `host/src/chat/group.rs`,
`host/src/chat/group/chats.rs`, `host/src/mcp.rs`, `host/src/agent/bot/session.rs`, `host/src/api/{bots,http}.rs`,
`host/src/screen/{computer,lock,cua,helper,helper_tools}.rs`, `host/crates/sandbox/src/{lib,policy}.rs`,
`host/src/sandbox/`. Line numbers below are from that commit.

## Words

- **Home computer**: the computer a bot lives on. Its agent, sign-ins, keys, instructions, memory, skills, routines
  and connectors stay there.
- **Remote computer**: another computer in one of the home computer's networks, running only the Codync host (the
  desktop app can install one over SSH: [using a Linux VPS](../architecture/connections.md#using-a-linux-vps)).
- **Remote folder**: `{computer, path}` on a remote computer, written `vps:/srv/app` wherever a person or the model
  reads it (`computer` is the name the
  network shows, `vps.home` when the name is in several networks, as for bots).
- **Remote grant**: what a remote computer lets one bot of another computer do on it (files, shell, screen), kept on
  the remote.

# A. Remote computers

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
| D′. D with the agent's built-in tools turned off | superseded by the owner (2026-12-19): agents differ in whether and how they can turn them off, so it needs per-agent handling, and the bot loses its home computer |

**Decided** (2026-12-19): one bot may be granted several computers, so **every remote tool takes an explicit
`computer`** naming which one, and `remote_computers` lists the computers it may use.

**Decided** (2026-12-19, the owner, for the prompt cache: the user turns computers on and off mid-session, and the
tool set is large): **everything about remote computers is append-only for the agent's context.**

- The `remote` server's tools and their descriptions are **fixed**: the same for every bot, no computer's name or
  grant inside a description ("On another computer named by `computer`: …"), never a `tools/list_changed`. Grants are
  checked when a tool is called (refused with what `remote_computers` would say), never by hiding tools.
- The server's presence doesn't depend on a grant (a server added mid-session needs a new session): it is mounted
  for **every bot while this computer is in a codync-network with at least one other computer**, so turning a
  computer on or off never changes a session's servers.
- Grant and online changes reach the agent only as a note appended at the **start of its next turn**
  (a warm patch, [A.8](#a8-keeping-the-two-computers-apart)), never by rewriting the system prompt or an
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

**Checked in phase 0** (2026-12-19, from the code and [upstream agents](../upstream-agents/README.md)): every agent
is handed the servers the same way (ACP `mcpServers`, stdio). Claude Code (`--mcp-config`), Codex (`mcp_servers`) and
Pi (0.99+, through its launcher) load them by name; Grok Build, Hermes and OpenCode only through their own tool search
or Code Mode; Antigravity through its `call_mcp_tool`; Gemini CLI not in an untrusted folder; Cline never; Cursor,
Copilot and Amp unknown. An agent that doesn't load them simply gets no remote tools, as it gets no computer use
today. The mid-session note is the cold-rebase plan's **warm patch** (`Tag::WarmPatch`, `kind="computers"`).

## A.2 Transport: a call on codync-network

The network is the only host-to-host relationship ([connections](../architecture/connections.md#relationships):
"Network is the only host-to-host relationship"), so the tools go home host → network → remote host. No SSH from host
to host: the desktop app's SSH list stays the app's ([connections](../architecture/connections.md#relationships)).

What the network carries today doesn't fit: the wire has three requests, `Join`, `Hello` and `Deliver`
(`host/crates/network/src/wire.rs:130-145`), a letter body is at most 64 KiB and a frame 1 MiB (`wire.rs:15,22`), and
the design says **"Letters, not calls: the sender goes on at once and the reply arrives as a new turn"**
([design](../design/codync-network.md#letters-quiet-by-design)). A tool call has to wait for its result, and a
screenshot or a file is bigger than a letter.

**Built** (A1, as [remote computers](../features/remote-computers.md#calls) describes; differences below and in the
[answered decisions](#decisions-for-the-owner)): a second kind of traffic beside letters, **calls**, in the crate:

- `Request::Call {id, caller: {agent, session}, op, args}` opens its own bidirectional QUIC stream on the connection
  the two computers already keep. The answer is a sequence of frames (`Response::Chunk {seq, data}` … then
  `Response::Done {result}` or `Response::Failed {reason}`), each frame within the 1 MiB `MAX_FRAME`, so a 30 MB file or
  a 3 MB screenshot travels as chunks with a running SHA-256 checked at the end. `Request::Cancel {id}` stops one.
- The crate only carries them: it checks the caller is a roster member (as `Deliver` does, `node/inbound.rs:69-75`)
  and hands the call to the host with the caller's **authenticated** computer (its endpoint's roster entry, never a
  field of the body). `caller.agent` and `caller.session` are what the home host says; the remote can't check them,
  so a grant to one bot is only as strict as that computer is honest ([A.3](#a3-the-grant-on-the-remote-computer)).
- No outbox, no hop count, no budget of letters: a call to a computer that is away fails after one try (within 24 s,
  [limits](../features/remote-computers.md#limits-a1)) with "vps is away", and the agent decides what to do.
- A call doesn't start a turn on the remote: nothing runs there but the host's own code for that op.
- The ALPN stays `codync-network/0`; an older remote reads a `Call` it doesn't know and closes the stream with no
  answer (checked in phase 0), which the home host shows as "too old" (`CallError::TooOld`).

This reverses a recorded design decision for one purpose (tools, not agents), so it is the owner's
[decision 1](#decisions-for-the-owner). The crate's version gets a minor bump.

On the home host, the `remote` MCP server is a stdio process like the others (`codync-host mcp remote --bot <id>`),
forwarding to a new local method `remoteCall` (loopback only, `devices::permit`), which checks that the computer is
on for this bot (its last known grant), then makes the call; the remote checks the grant again. Its timeout is the op's (`remote_bash`'s
`timeout`, at most 10 minutes) plus a margin, set per op in `mcp.rs` beside `computerCall`'s.

## A.3 The grant on the remote computer

Adding a computer to a network lets its bots *message* this computer's bots, each turn held to an access level
([access rules](../features/codync-network.md#access-rules)). A remote call is not a turn: it acts as the remote
host's OS user with no agent in between, so no ceiling holds it. **Built in A1** (storage, `setRemoteGrants`, the
`grants` op, pruning, the activity list: [the grant](../features/remote-computers.md#the-grant); the grant request, its
Allow and `grants approve`, and revoking that stops jobs come with A2): a grant of its own, kept on the remote,
per bot of another computer, **off by default**:

| Grant | Allows | Implies |
|---|---|---|
| `files` | `remote_read/write/edit/glob/grep/copy` inside the granted folders | — |
| `shell` | `remote_bash`, `remote_job` with the granted folders as the working directory | files |
| `screen` | the remote's computer use ([A.5](#a5-computer-use-on-the-remote)) | — (separate: a screen grant gives no files, files no screen) |

- A grant is `{network, bot: "lead@laptop" | "*@laptop", folders: [path], files, shell, screen}` kept by the
  remote host (kv `remote_grants`). It names **a bot** on another computer (the user turns it on in that bot's
  Computer tab, [A.4](#a4-choosing-in-the-bots-computer-tab)). The remote checks the computer from the connection and
  takes the bot's name from the calling host: a grant to one bot holds against that host's other bots only as far as
  that host is honest, which the switch's explanation says.
- **Who may grant**: only someone the remote already trusts with all of itself, never the home host on its own (it
  can't grant itself access). Proposed: the user's device sets it on the remote directly (`setRemoteGrants`) when that
  device reaches the remote too: a phone paired to it (Use already includes running its bots in Bypass, so this adds
  no power the phone lacks), the remote's own desktop app or terminal UI, or the home desktop app through its SSH
  tunnel to a managed computer ([connections](../architecture/connections.md#relationships)). A device that doesn't
  reach the remote sends a **grant request** instead, through the home host to the remote as a call, which waits for
  Allow on the remote (a card on its devices, the terminal UI's notice, or `codync-host network grants approve`).
  Never from a bot or an app's token. Network membership stays loopback-only. Revoking works from any of these places
  and also from the home side (a bot may always give up access), and takes effect at once. **Decision 2**.
- Folders are resolved on the remote (symlinks followed, `..` refused) and every file op must stay inside one. Codync's
  data folder (`~/.codync`), the network keys and the remote's credentials (the sandbox's hidden list,
  `host/src/sandbox/`) are never inside, whatever folder is granted.
- `shell` is code execution as that user: the Shell toggle says so in those words. The granted folders bound the
  shell only with the sandbox ([A.6](#a6-isolation-on-the-remote)).
- A computer removed from the network loses its grants. Revoking stops its running jobs.
- The remote logs what each grant was used for (`remoteActivity`: time, bot, op, path or command, outcome), kept 30
  days, shown from the bot's row (A.4), so the user sees what was done there.

## A.4 Choosing, in the bot's Computer tab

**Decided** (2026-12-19): the UI is **bot-centric**. Every bot's details already have a **Computer** tab (its
computer's name and connection, a picture of its screen, the Use the computer switch:
[the bot details' Computer tab](../features/remote-screen.md#the-bot-details-computer-tab)). Remote computers go there,
under the bot's own computer: **Other computers**, the computers this bot could use, each with a switch that turns it
on for this bot. No per-computer screen lists bots.

A row, one per computer in the bot's computer's networks whose host can serve remote work:

```
Other computers
 [badge] vps            Online             (switch: on)
         Files  ✓   Shell  ✓   Use the computer  –      (three toggles; Use the computer only where vps can)
         Folders: /srv/app, /srv/tools        Add folder
         Now: npm run dev (job, 2 h) · Stop
 [badge] studio-mac     Away since 09:12   (switch: off)
 [badge] desk           Codync on desk is too old for this
```

- **The switch** turns the computer on for this bot with Files on and the folders the user picks (a folder picker on
  that computer, `remoteBrowse`). Off revokes every grant this bot has there and stops its jobs and its hold on that
  screen. Turning on, or raising a toggle, sets the grant on the remote (A.3): at once when this device reaches that
  computer, otherwise it reads "Waiting for Allow on vps" until someone allows it there.
- **The toggles** are the grant: Files, Shell (turns Files on; its help says "runs commands on vps as its user"),
  Use the computer ("sees and controls vps's screen"; enabled only while the remote reports `computerUse`, else
  disabled with "Set up Computer access on vps first", A.5). Each
  explains what it gives in a line under it, as the local Use the computer switch does.
- **Now** lists what this bot is running there (background jobs, "using the screen"), each with Stop, read from the
  remote with a `jobs` op; **Activity** opens the remote's activity list for this bot (A.3).
- **States**: loading (the shared spinner), away (the row stays, toggles read-only, "Away since …"), no network (the
  section says "Add this computer to a network to let its bots work on other computers" and links to the Network
  page), the remote too old (row disabled with the reason), refused (the reason the remote gave).
- **Projects and threads**: with at least one computer on, a project's folder and a new thread's folder may be on it:
  the folder pickers (desktop `ThreadStart.tsx`, iPhone `FolderPicker`, Android's folder picker, the TUI's) get a
  computer row above the folders, listing the bot's own computer first, then the computers on for this bot. A thread
  or `add_task` with `folder` on another computer gets it as its remote folder and still works in the bot's folder at
  home; a worktree for it is made **by the remote host** (a `worktree` op: `git worktree add` beside the repository
  there), and removed by it when the thread ends ([work](../features/work.md)).

**Data and API** (host owns the logic): the bot's computers are the grants themselves, read from each remote, so
nothing on the home host can drift from what the remote allows. The home host keeps only a cache for listing offline
computers. Methods on the home host: `botComputers {botId}` (the rows above: each computer, online, grants, folders,
running work, `computerUse`, whether it can serve remote work), `setBotComputer {botId, computer, on, files?, shell?,
screen?, folders?}` (sends the grant request when the device can't set it on the remote directly),
`stopRemoteWork {botId, computer, id}`, `remoteBrowse {botId, computer, path}`. On the remote: `setRemoteGrants`,
`remoteGrants` and `remoteActivity` (A.3). A `botComputers` event tells open clients when a row changes.

**Clients** (every one in the same change, [AGENTS.md](../../AGENTS.md#cross-platform-ui-changes)):

| Client | Where |
|---|---|
| Desktop (macOS, Linux, Windows) | the Computer tab of the bot inspector (`views/chat/ComputerTab.tsx`), and the bot editor beside Use the computer (`views/bots/BotEditorView.tsx`) |
| iPhone | `BotComputerPage.swift` in bot details (`BotDetailsView.swift`), with the shared controls (`ToggleStyle.codync`, `CardSection`) |
| Android | `BotComputerTab.kt`, with the `design` module's controls |
| Terminal UI | the bot's Computer page (`host/src/tui/sheets/computer_view.rs`): the rows as a list, Space toggles the selected switch, `f` / `s` / `u` toggle Files, Shell, Use the computer, `a` adds a folder |

**The Allow card on the remote** (a grant request from a device that doesn't reach it): "Lead on laptop asks to use
vps: Files, Shell in /srv/app", with Allow and Decline, and what each toggle gives in a line under it. It is a card in
the chat of the remote's lead bot, like a pairing request on each client: the iPhone and Android's system
confirmation (`.confirmation` / `ConfirmationDialog`) from the card, the desktop's `Dialog`, the terminal UI's notice
(`a` allow, `d` decline); with no device open it waits up to a day, then the home row reads "Not allowed".

A tool row in a chat that ran on another computer shows the computer (`vps`) beside its name on every client. The
website's pictures of the Computer tab (`web/app/components/`, `web/public/screens/`) and the manual (the computer
use page and a new section on other computers) change with them.

## A.5 Computer use on the remote

**Decided**: when the remote has granted it, the bot also gets that computer's screen.

- **Where it runs**: the remote's own computer use, unchanged: its `screen::computer_tools` / `screen::computer`
  (`host/src/screen/computer.rs:72,133`), its driver and, on a Mac, its Codync Screen. The home host forwards
  `remote_screen` as a `screen` call; the remote host runs it as it runs `computerCall` today, with the caller as the
  session. Today those functions take a local bot id (its Use the computer switch, the lock's holder, the driver
  session `codync-<bot>`), so they grow a caller from elsewhere: the grant in place of the switch, `<bot>@<computer>`
  as holder and driver session.
- **Tools**: `remote_screen_tools {computer}` lists that computer's tools (they differ per platform; today 16 driver
  tools plus `type_login`, `computer-use.md` § Tools), and `remote_screen {computer, tool, args}` calls one. One
  `remote` server stays the only addition; the agent picks the computer per call.
- **Grant**: `screen`, separate from files and shell and shown as the strongest ("sees and controls everything on this
  screen, signed-in apps included"). It also needs the remote's own computer access set up: the macOS grants on the
  remote Mac (someone at it, once), the portal on GNOME/KDE.
- **The remote must be ready itself** ([computer use](../features/computer-use.md#computer-access-setup)): on a Mac,
  Codync Screen's Screen Recording and Accessibility granted at that computer's desktop app, with Remote screen on;
  on Windows and Linux X11 / Sway it is always available; GNOME/KDE need their portal set up. The remote reports this
  as its `computerUse` (`Screen::computer_use`, `computer.rs:59`) in its `grants` answer. **Decided**: the bot's
  Use the computer toggle for that computer is enabled only while it is true, otherwise disabled with "Set up Computer
  access on vps first" (not hidden, so the user knows what's missing); `remote_computers` says the same to the agent.
  Not the "graphical session" check (`helper.rs:152`), which is false on Windows where computer use works. A VPS with
  no display reports false; a Codync cloud computer's Xvfb desktop reports true
  ([cloud computers](../features/remote-screen.md#cloud-computers)).
- **The computer lock** (`screen/lock.rs`) is the remote's, reused as it is: it already holds sessions working on
  requests from other computers over codync-network ([computer use](../features/computer-use.md)). One session at a
  time there, the caller's session named
  `<bot>@<home computer>` (its turn or thread), waiting up to 2 minutes like any other and shown to the remote's users
  as "Lead on laptop is using this computer". A call from elsewhere has no live turn on the remote, so the hold lapses
  20 s after its last call (`AGENT_HOLD`), and the home host releases it when the turn ends (a `release` op). A phone
  taking over Remote screen on the remote limits it to tools that look, as for local bots.
- **`type_login`**: not offered remotely in this plan. Saved logins live on the home computer; typing one on the remote
  would send the password across. **Decision 5**.
- **Size and latency**: a full-resolution PNG (1–4 MB on a 1080p–5K screen) travels as chunks; the home host asks for
  `max_image_dimension` 1280 by default (`get_window_state`'s own option, `cua_tools.json`), and the Linux portal path
  already returns a 1280 px JPEG (`helper_tools.rs:14`). Expected: a few hundred KB, one round trip plus transfer
  (tens of ms on a LAN, a few hundred over a relay; to be measured in phase 0).
- **Platforms**: whatever computer use supports on the remote: macOS (through its Codync Screen), Windows, Linux X11 /
  Sway, and GNOME/KDE portals (after their setup). It doesn't depend on the [split](computer-use-split.md): the remote
  calls its own `screen::computer` either way, and the split's changes stay behind that call.

## A.6 Isolation on the remote

The home computer's sandbox ([Codync sandbox](../features/codync-sandbox.md)) holds the home agent; it can't reach the
remote. **Proposed**: on the remote, `remote_bash` and background jobs run wrapped by codync-sandbox on that host
(`sandbox::wrap_command`, which takes any shell line, `host/src/sandbox/mod.rs:521`): writable = the granted folders
plus a temp folder, Codync's data folder and credentials hidden, network on. **Decided** (first answer, 2026-12-19):
the sandbox always on where the remote's `probe()` can hold it, no per-grant switch. **Changed** (maintainer,
2026-12-20): on by default, with a per-grant switch (per bot per remote computer, stored with the grant on the remote)
the user may turn off: a project whose commands need what the sandbox hides (a tool's own credentials, a system-wide
install) had no way to work there. Off is a security downgrade, so only what may set grants turns it off (the remote's
own devices, or its Allow card for a request; never a bot's token), the switch says what it stops protecting, the
change is in the remote's activity list and counted, and turning it back on stops the jobs started without it. Where
it is `Partial` the switch lists the gaps; where it is `Unsupported` (Windows before 11 24H2) there is no switch and
the row says commands run as they are. Built: [the grant](../features/remote-computers.md#the-grant). A plan thread (and `/side`) gets only the read tools, and the remote runs them
as reads. This needs a sandbox profile of its own (`Profile::RemoteShell`), not tied to a `BotConfig`.
(Decision 4, answered.)

## A.7 The remote folder's own files: instructions, skills, `.mcp.json`

The agent reads `AGENTS.md`, `CLAUDE.md`, skills and `.mcp.json` from its own cwd on the home computer; it won't find
the remote folder's.

- **Instruction files**: at a turn's start (and when a thread starts with a remote folder) the home host reads the
  remote folder's `AGENTS.md` / `CLAUDE.md` (the folder and its parents up to the granted root) with a `files` call and
  adds them to the prompt as `<remote_project_instructions computer="vps" path="/srv/app">` (built by `host/src/prompt`,
  [prompt format](../architecture/prompt-format.md)), at most 32 KiB; longer ones are named with a hint to
  `remote_read` them. Unchanged files aren't sent again in the same session.
- **Skills** in the remote folder (`.claude/skills`, `.agents/skills`): their names and descriptions are listed in the
  same block; the agent reads one with `remote_read` when it needs it. They aren't installed at home.
- **`.mcp.json`** in the remote folder: not run, here or there, in this plan. Running stdio MCP servers on the remote
  would make the host a process launcher for anything in that folder. **Decision 6**.

## A.8 Keeping the two computers apart

With both tool sets on, the new risk is the model mixing up the sides: a built-in `Read` of a remote path, a local
`Bash` meant for the remote, a remote edit of a file it read at home. Per [guide, don't fence](../architecture/overview.md#guide-agents-dont-fence-them),
this is handled by guidance and by names, not by blocking the agent's own tools:

- **The computer is always named**: every remote tool takes `computer` as its own required argument, and everything
  the model reads writes a remote place as `computer:/path` (`vps:/srv/app/x.ts`): the prompt, tool descriptions,
  every result and every error. A path with no computer is always the home computer's. A remote tool given a path that
  starts with another computer's name (`path: "vps:/srv/app"`) is answered with how to call it, not guessed.
- **The prompt says where it is**: a `<computers>` block (built by `host/src/prompt`) at session start: "Your folder
  and your own tools (Read, Edit, Bash…) are on laptop. vps:/srv/app is on another computer: use the `remote_*` tools
  there (search for them if they aren't loaded); your own tools can't see it." When a computer is turned on or off, a
  grant changes or a computer comes or goes, the next turn starts with an appended note saying what
  changed (`<warm_patch kind="computers">`, the cold-rebase plan's warm patch), never a rewrite of the
  first block. Each thread's brief names its remote folder the same way.
- **Tool descriptions** start with the side, the same for every bot: "On another computer named by `computer`: …".
- **Results carry the computer**: `remote_bash` returns `vps:/srv/app $ <command>` before its output, so a later local
  command isn't mistaken for one that ran there.
- **Analytics** count the mix-ups the host can see, to know whether the guidance works: a remote tool called with a
  missing or unknown `computer`, or a `computer:` prefix inside `path` (`remote_path_mixed`).

## A.9 Long commands, disconnects, sizes

- `remote_bash` waits up to `timeout` (2 minutes by default, at most 10), then the command goes on as a background job
  and the result says so with its id. Output is kept on the remote in a 1 MiB ring per job; a result shows the first
  and last 15,000 characters, with a note of what was left out.
- **Dev servers** run as background jobs and stop with `remote_job stop`, when the grant is revoked, or after 24 hours
  without anyone reading them. Their ports are on the remote; reaching one from the home computer (a forward over the
  call stream) is **decision 7**, not in this plan.
- **Disconnects**: a call whose stream breaks fails with "lost vps while running; the command may still be running as
  job <id>"; foreground commands are started as jobs from the beginning, so a break never kills one. Every call
  carries an id; a retry with the same id gets the first answer (the remote keeps answers for 10 minutes), as
  `awaitAction` does at home (`mcp.rs:405-515`).
- **A remote host restart** ends its jobs and its holds on the screen; the next call says so.
- **Large and binary files**: `remote_read` reads at most 256 KiB per call (with `offset`), and describes a binary
  instead of returning it (images are returned as images, scaled to 1,568 px at most); `remote_write` takes at most
  1 MiB; `remote_copy` moves anything up to 2 GiB in chunks, checked by hash.
- **Windows remotes**: paths are `pc:C:/Users/me/app`; the shell is the one `shell.rs` picks there.

## A.10 Permissions at home

- A `remote_*` call is a tool of the agent's own, as `computer` and connector calls are today ("The computer and
  connector servers are the agent's own tools, which its mode holds", `host/src/api/bots.rs:74-76`): the agent's own
  permission mode decides whether it asks the user first (how each agent's modes treat an MCP tool call is unverified
  here: as for `computer` today, nothing new). Codync answers no permission request on its behalf
  ([official launch and permissions](../architecture/permissions.md)).
- A turn held to a ceiling (a request from an app, a session or another computer under `ask` or `auto`) gets only the
  read tools (`remote_computers`, `remote_read`, `remote_glob`, `remote_grep`), in line with package 5 of
  [requests from other computers](network-request-trust.md) (no computer use under a ceiling): the `remote` server
  joins `UNDER_CEILING` with those four only.
- A thread started by an outside app below Allow, or a plan thread, gets the same read tools.

## A.11 Security

New attack surface, in plain words:

- **A computer with a `shell` grant runs code on the remote as its user.** Anyone who controls the home computer, or a
  bot on it that a prompt injection steers, has that too. Hence: off by default, granted on the remote, per
  bot and folder, sandboxed where possible, every use in the remote's activity list, revoked in one step.
- **The bot bridges two computers**: text read on one side can make it act on the other (a poisoned README on the VPS
  asking it to `remote_copy ~/.ssh` from home). The home computer's files are not protected from this by the remote's
  grant; the agent's own mode and the user's approvals are what stand between. The prompt says it; the Computer tab
  says it.
- **A cloud computer as the home computer**: its provider can run code there, so a grant to it is a grant to them. A
  computer the account lists as a Codync Cloud machine gets at most `files` without `shell` or `screen` unless the
  remote's user confirms the warning (with package 3 of [requests from other computers](network-request-trust.md)).
- **Identity**: the remote takes the caller's computer from the authenticated connection only. A call naming a bot
  is trusted only as far as its computer is.
- **Paths**: canonicalized on the remote; a file op outside the granted folders, into Codync's data folder, or through
  a symlink out of them is refused and counted.
- **Screen**: see A.5; `type_login` stays home.
- A review against [security check](../guides/security-check.md) runs on each phase's pull request.

## A.12 Analytics

Feature use only, never paths, commands or content ([analytics](../features/analytics.md#adding-a-feature)):

- `remote_call` (home): `op`, `outcome` (`ok`, `failed`, `refused`, `away`, `timeout`, `cancelled`), `failure`
  (`no_grant`, `outside_folder`, `too_old`, `lost`, `sandbox`, `too_large`), duration and size buckets.
- `remote_call_served` (remote): `op`, `outcome`, `sandboxed`.
- `remote_grant_changed` (remote): which grants on/off, `sandbox`, folder count; `remote_sandbox_changed` (remote): the
  sandbox turned `off` or back `on`, `allBots`.
- `bot_computer_changed` (home): `on`, which toggles, `via` (`direct`, `request`); `remote_folder_used` (home):
  `where` (`project`, `thread`).
- `remote_screen_call` (both): `tool`, `outcome`, lock wait bucket.
- `remote_path_mixed` (home): `kind` (`no_computer`, `unknown_computer`, `prefix_in_path`), the mix-ups of A.8.

# B. Groups across computers

Today a group's members are "one or more distinct agent bot IDs on the same computer"
([groups and replies](../features/groups-and-replies.md#data-all-over-the-existing-sync-bot-and-entry-events)),
enforced by `valid_members` (`host/src/chat/group.rs:126`). Only the two-bot conversation crosses computers, as one
one-member group per computer with `conversation.peer` ([two bots' conversations](../features/groups-and-replies.md#two-bots-conversations)).

## B.1 Design

**Decided**: bots on different computers can be in one group, and the group (its transcript) is kept on the computer
where it was created, the **owning computer**: it holds the authoritative transcript and runs the turn order.
**Decided**: computers are peers, with no fixed master: any of them can create a group and becomes that group's owner.
**Decided**: it needs only codync-network: two computers in the same network whose access rules let their bots
message each other can share a group. Neither has to manage the other over SSH, be in the same account or be paired
to the same phone.
**Decided**: only the user's **own** computers. Proposed test: the member's computer is in the owner's Codync account
(the account's computer list, [connections](../architecture/connections.md#headless-computers)); a network computer
outside it isn't offered in the member picker and its group letters are refused. **Not planned**: other people's
computers in a shared network.

- **Members**: `members` keeps local bot ids; a new `remoteMembers: [{id: "reviewer@desk", name}]` holds the others
  (no new kind of bot row on the owner). `createBot` / `updateBot` take `name@computer` ids from `list_bots`'
  directory; `valid_members` accepts them when the network offers that bot.
- **Joining**: the remote computer is asked once per group (a card in the remote bot's chat: "Lead on laptop added
  Reviewer to the group *Launch*"), Allow or Decline, kept as a rule of the remote (`group:<owner>/<group> → reviewer`,
  at a level, `auto` by default). Without it the member shows "waiting for desk" and is skipped.
- **Turn order** stays on the owner (`Rooms`, `group.rs`'s `run` / `speakers`): a remote member's turn is a **group
  letter**, `Deliver` with `meta.group = {id, name, round, members}` and a body of the room's new lines (the
  `<group_chat>` block `member_prompt` builds today, `group.rs:542-649`: up to 24 lines, a bot's clipped to 2,000
  characters; at most 64 KiB, oldest dropped first).
- **On the remote**, the host turns it into a turn in a side session of its own,
  `groupchat-<owner>.<group>.<bot>` (the naming of [conversations](../features/conversations.md)), and builds the member's prompt
  itself (its own chat snapshot, held to the remote's level for the owner), so a remote member's own chat never
  travels. Its reply goes back as a letter (`reply_to` the group letter), and the owner stores it as an entry authored
  `reviewer@desk` with the name it was offered under.
- **Where the transcript lives: one copy, on the owner** (**proposed, awaiting the owner's pick**, decision 12). A
  member computer keeps only its bot's own agent session for the group (the side session above); the owner sends it
  only the lines that are new since that member's last turn. Its clients list the group as "Launch (on laptop)" and
  read it from the owner through codync-network: the member's host forwards the client's `history` and the live lines
  to the owner as a call ([A.2](#a2-transport-a-call-on-codync-network)) and relays the answer, so no transcript is
  stored on the member. While the owner is away the group is shown offline and can't be read. Alternatives:

  | Option | Member computers keep | Owner away | Cost |
  |---|---|---|---|
  | **One copy on the owner** (proposed) | their bot's session only | offline, unreadable | needs calls (A.2); nothing to keep in step |
  | Full copies on members | every line, as each side of A ⇄ B keeps its record, upserted by the owner's entry ids | readable, paused | every line sent to every member; copies to repair after a gap |
  | Read-only cache on members | the lines their apps last read, marked as a cache | the cache, read-only, "as of …" | a smaller copy, still kept in step |

- **Writing from a member computer** (**decided**), while the owner is online: (1) the user writes in the group from a
  member computer's client: its host forwards the message to the owner as a group letter, the owner stores it as the
  user's ("from desk") and runs the turn order as for a message written there; (2) a member bot posts on its own (a
  report or follow-up coming due, [speaking up by itself](../features/groups-and-replies.md#speaking-up-by-itself), or
  after a routine run): its host forwards it the same way and the owner's room
  takes it as that bot's line. **Proposed** for the owner away: the member host keeps the message in a queue of its
  own (kept in its database, so a restart doesn't lose what the user typed) and delivers it when the owner is back;
  its client shows it as pending ("Waiting for laptop") under the unreadable group, and the user can delete it before
  it goes.
- **@-mentions** of a remote member work as for a local one; the remote member's own @-mentions come back in its reply
  and the owner's room runs them.
- **Permission cards** of the remote member's turn appear on the remote computer (its apps), where the agent runs; the
  owner's group shows "Reviewer is waiting for approval on desk".
- **Work started from a group** ([starting work from a group](../features/groups-and-replies.md#starting-work-from-a-group))
  by a remote member runs on its computer, as its threads.

## B.2 Limits, offline, restart

- **Budgets**: the network's guard (`guard.rs:12-15`) allows a burst of 5 letters per pair of agents, then one every 2
  minutes, and refuses the same words twice in 10 minutes; [conversations](../features/conversations.md) keeps the burst as "a
  security boundary between computers". A busy room would hit it within a round or two. **Proposed**: group letters
  of a group the remote's user allowed (B.1) don't count against the pair's burst; they count against the room's own
  limits (`groupRounds`, `groupReplies`) and a per-group cap on the remote (60 per hour). **Decision 8**.
- **Hops**: a group letter starts no chain (it is the owner's room turn, not a handoff), so the 8-handoff count doesn't
  apply; `message_bot` from within it does as today.
- **The owner away**: the group **pauses** (**decided**): no turns run without the owner. Member computers show it
  offline (with one copy, unreadable) and queue what is written there (B.1). It goes on when the owner is back, from
  its own transcript, the queued messages first, in the order they were written.
- **A member away**: the owner's room waits `MEMBER_TIMEOUT` (10 minutes, `group.rs:39`) for a member. A group letter is not
  left in the outbox for a day: if the remote is away when its turn comes, the member is skipped this round with a line
  "Reviewer on desk is away", and the next round sends it the lines it missed (up to the same 24). A late answer is
  shown as late, as `answered_late` does for local members.
- **Restart**: a restart of either host ends the room turn in flight (as requests to and from other computers end
  today, `chat/team/restart.rs`); nothing is resumed.

## B.3 Clients and analytics

- Group editor on every client (desktop, iPhone, Android, terminal UI): the member picker adds a section per network
  computer from `list_bots`' directory, rows marked with their computer; a member waiting for its computer's Allow
  or away shows so. On a member computer the group is listed with its owner ("Launch · on laptop"), read through the
  owner and written to it; while the owner is away it is shown offline ("laptop is away"), and messages written then
  show as pending ("Waiting for laptop") with Delete. Creating a group works the same on every computer (it becomes the
  owner).
- Analytics: `group_remote_member` (`added`, `allowed`, `declined`, `removed`), `group_remote_turn` (`outcome`:
  `answered`, `late`, `away`, `refused`, `limited`), on the owner; `group_remote_turn_served` on the remote;
  `group_remote_post` (`from`: `user`, `bot`; `outcome`: `delivered`, `queued`, `dropped`, `refused`) and
  `group_remote_read` (`outcome`: `ok`, `owner_away`, `failed`) on the member computer.

# Phases

Each part is built whole: every phase of A, or none; every phase of B, or none.

| Phase | What | Needs |
|---|---|---|
| 0 | Spikes: an older host's answer to an unknown request; call stream throughput and latency over a public relay and directly (a 3 MB screenshot, a 100 MB copy); sandbox wrapping a single command on the three OSes | decisions 1–2 |
| A1 (**Built**) | crate: `Call` / `Chunk` / `Done` / `Cancel`; host: call dispatch, `remote_grants`, `setRemoteGrants`, activity, `grants` op | 0 |
| A2 | `remote` MCP server with the file and shell tools, jobs, sandbox profile, `<computers>` and instruction-file prompt blocks, the bot's Other computers, project and thread folders on them, the grant request and its Allow card, the remote worktree op, every client's UI, manual | A1, decisions 3, 4, 6 |
| A3 | remote screen: `screen` grant, lock holder from elsewhere, image sizing, every client's grant UI | A2, decision 5 |
| B1 | `remoteMembers`, the remote's Allow, group letters and their budget, writing from member computers and its queue, reading through the owner, every client | decisions 8, 12; A1's calls with one copy on the owner |

Releases: each phase a minor bump; the crate (`codync-network`) a minor bump in A1 (and B1 if the guard changes).
Additive on the wire: older apps don't show remote folders or remote members (unknown fields), so no `minApp` raise.

# Decisions for the owner

**Answered** (2026-12-19): 1 yes, a call kind for tools; 2 off by default per bot, any device that reaches the remote
(a paired phone included) may grant, plus the grant request allowed on the remote; 3 three toggles, files < shell,
screen separate; 4 the sandbox always on where available (no per-grant switch), changed 2026-12-20 to on by
default with a per-grant switch the user may turn off (A.6); 5 `type_login` left out; 6 a remote
folder's `.mcp.json` never run; 7 ports not forwarded; 10 no extra screen, the Allow cards and the activity list are
enough; the rest as proposed. A1 as built differs from A.2 in two small ways: the answer starts with a `Started`
frame (it tells a stale connection and an old computer apart from a slow op), and a retry with the same id while the
first still runs is refused (the remote keeps finished answers, A.9).

1. **Calls on the network**: add a call kind beside letters (A.2), reversing "letters, not calls" for tools only?
2. **Who grants**: off by default, per bot; set on the remote by a device that reaches it (a paired phone included),
   otherwise a grant request allowed on the remote (A.3)? Or only from the remote's own desktop app and terminal?
3. **Grant levels**: three toggles, `files` < `shell`, and `screen` separate (A.3)? Or the switch alone, giving all three?
4. **Sandbox on the remote**: always on where available, or a per-grant switch the user may turn off (A.6)? (Answered
   twice: always on, then on 2026-12-20 a per-grant switch, on by default.)
5. **`type_login` on a remote screen**: leave it out (passwords stay home), or allow it with the login sent over the
   network's end-to-end connection (A.5)?
6. **A remote folder's `.mcp.json`**: never run (proposed), or run its servers on the remote (A.7)?
7. **Remote dev server ports**: leave them on the remote, or forward one to the home computer over the call stream (A.9)?
8. **Group budgets**: let allowed group letters skip the pair burst in favour of the room's limits and a per-group cap
   (B.2)?
9. **Build order**: A only, B only, or both (B with one copy needs A1's calls)? And B on today's `group.rs` /
   `team/remote.rs`, or after [conversations](../features/conversations.md) (built), which rewrites both? Proposed:
   after it, so B's side sessions are its side sessions.
10. **The remote's own view of its grants**: with the UI bot-centric, the remote's user sees what other computers' bots
   may do there only in the Allow cards and the activity list. Enough, or should the remote's Computer tab (for its
   own computer) list them too, read and revoke only?
11. **Own computers without an account**: computers in no account can't show they belong to the same user. Leave them
   out of cross-computer groups (proposed), or trust a network all of whose computers are in no account (B.1)?
12. **Where a group's transcript lives** (B.1): one copy on the owner, read through it (proposed), full copies on
   every member computer, or a read-only cache on members?
