---
description: Read when you ask how the screen, the sandbox, long commands, instruction files, permissions, security and analytics of work on another computer were planned.
---

# What runs on the other computer

Part of the plan for [work on other computers, and groups across computers](../remote-computers-and-groups.md), as it was approved on 2026-12-19: "today" is that day, and line numbers are from commit `194c574b1`. What stands today is on [remote computers](../../features/remote-computers.md), which wins where this page differs.

## Contents

- [A.5 Computer use on the remote](#a5-computer-use-on-the-remote)
- [A.6 Isolation on the remote](#a6-isolation-on-the-remote)
- [A.7 The remote folder's own files: instructions, skills, `.mcp.json`](#a7-the-remote-folders-own-files-instructions-skills-mcpjson)
- [A.8 Keeping the two computers apart](#a8-keeping-the-two-computers-apart)
- [A.9 Long commands, disconnects, sizes](#a9-long-commands-disconnects-sizes)
- [A.10 Permissions at home](#a10-permissions-at-home)
- [A.11 Security](#a11-security)
- [A.12 Analytics](#a12-analytics)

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
- **The remote must be ready itself** ([computer use](../../features/computer-use.md#computer-access-setup)): on a Mac,
  Codync Screen's Screen Recording and Accessibility granted at that computer's desktop app, with Remote screen on;
  on Windows and Linux X11 / Sway it is always available; GNOME/KDE need their portal set up. The remote reports this
  as its `computerUse` (`Screen::computer_use`, `computer.rs:59`) in its `grants` answer. **Decided**: the bot's
  Use the computer toggle for that computer is enabled only while it is true, otherwise disabled with "Set up Computer
  access on vps first" (not hidden, so the user knows what's missing); `remote_computers` says the same to the agent.
  Not the "graphical session" check (`helper.rs:152`), which is false on Windows where computer use works. A VPS with
  no display reports false; a Codync cloud computer's Xvfb desktop reports true
  ([cloud computers](../../features/remote-screen.md#cloud-computers)).
- **The computer lock** (`screen/lock.rs`) is the remote's, reused as it is: it already holds sessions working on
  requests from other computers over codync-network ([computer use](../../features/computer-use.md)). One session at a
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
  Sway, and GNOME/KDE portals (after their setup). It doesn't depend on the [split](../../plans/computer-use-split.md): the remote
  calls its own `screen::computer` either way, and the split's changes stay behind that call.

## A.6 Isolation on the remote

The home computer's sandbox ([Codync sandbox](../../features/codync-sandbox.md)) holds the home agent; it can't reach the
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
the row says commands run as they are. Built: [the grant](../../features/remote-computers.md#the-grant). A plan thread (and `/side`) gets only the read tools, and the remote runs them
as reads. This needs a sandbox profile of its own (`Profile::RemoteShell`), not tied to a `BotConfig`.
(Decision 4, answered.)

## A.7 The remote folder's own files: instructions, skills, `.mcp.json`

The agent reads `AGENTS.md`, `CLAUDE.md`, skills and `.mcp.json` from its own cwd on the home computer; it won't find
the remote folder's.

- **Instruction files**: at a turn's start (and when a thread starts with a remote folder) the home host reads the
  remote folder's `AGENTS.md` / `CLAUDE.md` (the folder and its parents up to the granted root) with a `files` call and
  adds them to the prompt as `<remote_project_instructions computer="vps" path="/srv/app">` (built by `host/src/prompt`,
  [prompt format](../../architecture/prompt-format.md)), at most 32 KiB; longer ones are named with a hint to
  `remote_read` them. Unchanged files aren't sent again in the same session.
- **Skills** in the remote folder (`.claude/skills`, `.agents/skills`): their names and descriptions are listed in the
  same block; the agent reads one with `remote_read` when it needs it. They aren't installed at home.
- **`.mcp.json`** in the remote folder: not run, here or there, in this plan. Running stdio MCP servers on the remote
  would make the host a process launcher for anything in that folder. **Decision 6**.

## A.8 Keeping the two computers apart

With both tool sets on, the new risk is the model mixing up the sides: a built-in `Read` of a remote path, a local
`Bash` meant for the remote, a remote edit of a file it read at home. Per [guide, don't fence](../../architecture/overview.md#guide-agents-dont-fence-them),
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
  ([official launch and permissions](../../architecture/permissions.md)).
- A turn held to a ceiling (a request from an app, a session or another computer under `ask` or `auto`) gets only the
  read tools (`remote_computers`, `remote_read`, `remote_glob`, `remote_grep`), in line with package 5 of
  [requests from other computers](../../plans/network-request-trust.md) (no computer use under a ceiling): the `remote` server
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
- **A cloud computer as the home computer**: its provider can run code there, so a grant to it is a grant to them.
  **Built**: files, shell or the screen for such a computer's bot is given only once the user confirms a warning
  ([cloud computers](../../features/remote-computers/cloud-computers.md)).
- **Identity**: the remote takes the caller's computer from the authenticated connection only. A call naming a bot
  is trusted only as far as its computer is.
- **Paths**: canonicalized on the remote; a file op outside the granted folders, into Codync's data folder, or through
  a symlink out of them is refused and counted.
- **Screen**: see A.5; `type_login` stays home.
- A review against [security check](../../guides/security-check.md) runs on each phase's pull request.

## A.12 Analytics

Feature use only, never paths, commands or content ([analytics](../../features/analytics.md#adding-a-feature)):

- `remote_call` (home): `op`, `outcome` (`ok`, `failed`, `refused`, `away`, `timeout`, `cancelled`), `failure`
  (`no_grant`, `outside_folder`, `too_old`, `lost`, `sandbox`, `too_large`), duration and size buckets.
- `remote_call_served` (remote): `op`, `outcome`, `sandboxed`.
- `remote_grant_changed` (remote): which grants on/off, `sandbox`, folder count; `remote_sandbox_changed` (remote): the
  sandbox turned `off` or back `on`, `allBots`.
- `bot_computer_changed` (home): `on`, which toggles, `via` (`direct`, `request`); `remote_folder_used` (home):
  `where` (`project`, `thread`).
- `remote_screen_call` (both): `tool`, `outcome`, lock wait bucket.
- `remote_path_mixed` (home): `kind` (`no_computer`, `unknown_computer`, `prefix_in_path`), the mix-ups of A.8.
