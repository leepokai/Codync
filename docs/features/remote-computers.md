---
description: Read before you change how a bot works on another of the user's computers, its grant or the `remote` tools.
---

# Remote computers

**Being built** (2026-12-19), phase by phase, from part A of the [plan](../plans/remote-computers-and-groups.md). A bot
stays on its home computer (its agent, sign-ins, memory, skills) and works in a folder, a shell and on the screen of
another of the user's computers in the same codync-network, through Codync tools that run there. What is built so far
is below; the rest, and every decision, is in the plan.

| Phase | State |
|---|---|
| 0 spikes | **Done**: calls (below), and which agents load Codync's MCP servers ([plan](../plans/remote-computers-and-groups.md#a1-what-the-bot-gets)); the sandbox around one command with A2 |
| A1 calls and grants | **Built** |
| A2 the `remote` tools, the bot's Other computers, every client | **Built in the host** (below); the clients follow in their own change |
| A3 the remote's screen | **Built in the host** ([below](#another-computers-screen)); the clients follow with A2's |

Sources of truth: [codync-network design](../design/codync-network.md#letters-quiet-by-design) (calls beside letters),
[connections](../architecture/connections.md) (the network is the only host-to-host link),
[analytics events](../reference/analytics-events.md).

## Contents

- [Calls](#calls)
- [The grant](#the-grant)
- [The `remote` tools](#the-remote-tools)
- [Asking for a grant](#asking-for-a-grant)
- [The bot's other computers](#the-bots-other-computers)
- [Threads in a folder on another computer](#threads-in-a-folder-on-another-computer)
- [Another computer's screen](#another-computers-screen)
- [Limits](#limits)
- [Analytics](#analytics)

## Calls

Letters go on at once and are answered by another letter; a tool on another computer has to wait for its result, and
a file or a screenshot is bigger than a letter. So codync-network carries **calls** too, for the hosts' own code
(never an agent's turn): `Node::call` opens a stream on the connection the two computers keep, and the answer comes
as frames (`Started`, `Chunk`s, `Done` or `Failed`) of any total size. The design: [codync-network
design](../design/codync-network.md#letters-quiet-by-design).

On a host, `host/src/network/calls.rs` takes each network's incoming calls and routes them by `op` (`Op`); a feature
adds its ops there and answers them in its own module. `network::calls::ask` makes a call and reports it
(`remote_call`). The calling computer is known by its network key, never by the name it goes by.

| Op | Answered by | Does |
|---|---|---|
| `grants` | `remote_work` | what this computer lets the calling bot do here, its OS, its Codync version, its ops, and whether its screen can be used now (`computerUse`) |
| `revoke` | `remote_work` | the calling bot gives up its own grant here |
| `request` | `remote_work::requests` | the calling bot asks for a grant: an Allow card here ([below](#asking-for-a-grant)) |
| `read`, `write`, `edit`, `glob`, `grep`, `browse` | `remote_work::files` | the file tools, inside the granted folders |
| `list`, `get`, `put` | `remote_work::files` | the pieces of `remote_copy` |
| `bash`, `job`, `jobs` | `remote_work::jobs` | a command, and the background jobs it left |
| `worktree` | `remote_work::worktrees` | a git worktree for one of the caller's threads, and looking it over when the thread ends |
| `instructions` | `remote_work::instructions` | a granted folder's `AGENTS.md` / `CLAUDE.md` up to the granted folder, and its skills |
| `granted` | `remote_work::computers` | the calling computer changed what it lets one of this computer's bots (or `*`) do: this computer asks it again |
| `screen_tools`, `screen`, `screen_release` | `remote_work::screen` | this computer's screen tools, one of them run, and the caller's turn ended ([below](#another-computers-screen)) |

Every op checks the caller's grant first (`serve.rs`: `grants`, `revoke`, `request`, `granted`, `screen_release` need
none; `jobs` any; the file ops, `worktree` and `instructions` files; `bash` and `job` shell; `screen_tools` and
`screen` screen). An op that changes something keeps its answer 10
minutes by call id, so a retry after a lost connection gets the same answer instead of doing it twice.

Measured (phase 0, this Mac mini, two nodes direct over loopback, release build): a 100 MB answer in 1.4 s (74 MB/s);
a 3 MB one well under a second. A request a computer can't read (an older host's view of a call) ends its stream with
no answer, which the caller shows as "Codync on vps is too old for this".

## The grant

What bots of other computers may do on this computer is set **here**, per bot of another computer, and is **off by
default**. A grant (kv `remote_grants`, `remote_work/grants.rs`) names the network, the computer by its network key
(never by its name, so no other computer inherits it), the bot's address name there or `*`
for all its bots, and what it gives:

| Grant | Allows | Implies |
|---|---|---|
| `files` | reading, writing and searching files in the granted folders | — |
| `shell` | running commands with a granted folder as the working directory, as this computer's user | files |
| `screen` | seeing and controlling this computer's screen | — (separate) |

With `shell`, the grant also keeps whether its commands run in this computer's sandbox (`sandbox`: `on`, the default
for every new grant and for grants saved before the switch existed, or `off`). Off is the user's choice here, a
security downgrade: an unsandboxed command reaches everything this computer's user can, Codync's data folder (its
token, the saved grants) and the credentials included, so the folder limits and the other toggles no longer hold that
bot. Without `shell` the switch goes back to on. Turning it off or back on is kept in the activity list (op
`sandbox`, `off` / `on`) and counted (`remote_sandbox_changed`). Where this computer can't run the sandbox
(`Unsupported`, Windows before 11 24H2) commands run as they are whatever the switch says; where it is `Partial` the
gaps are shown under the switch.

- Folders are checked when set: full paths of folders that exist here, kept canonical (symlinks followed), at most 32.
  Files and shell need at least one.
- A computer that leaves the network loses its grants here at once (`remote_work::prune` on every roster change,
  and when this computer leaves a network). Pruning is per network: a network still starting (no members read yet)
  never drops another network's grants.
- What each grant was used for is kept here 30 days (`remote_activity`, `store/remote_activity.rs`: time, computer,
  bot, op, path or command, outcome), never sent anywhere.

Methods (any device that reaches this computer, a paired phone included; never a bot's sandboxed token):
`remoteGrants` (every grant, with its computer's name now and whether it is online), `setRemoteGrants {network?,
computer, bot, files, shell, screen, sandbox?, folders}` (all off revokes; `sandbox: "off"` turns the sandbox off, left
out it is on), `remoteActivity {computerId?, bot?, limit?}`;
and on the home side `remoteGrantsThere {network?, computer, bot}`, which asks that computer now (`computer` may also
be `name.network`).

The terminal: `codync-host network grants` lists them, `grants set <computer> <bot> --files --shell --screen
[--no-sandbox] --folder <path>` sets one (no flags revokes), `grants ask <computer> <bot>` asks another computer what it lets this one's bot
do, `grants activity` shows what other computers' bots did here.

## The `remote` tools

A bot's agent gets the `remote` MCP server (`codync-host mcp remote-work`, `host/src/remote_work/tools.rs`) while
this computer is in a network with at least one other computer. Its tools, the same for every bot and fixed whatever
is granted (grants are checked when a tool is called, so a grant changing never changes the tool list or the
instructions, and the prompt cache holds): `remote_computers` (the computers and what each lets this bot do),
`remote_read`, `remote_write`, `remote_edit`, `remote_glob`, `remote_grep`, `remote_bash`, `remote_job`,
`remote_copy`, `remote_screen_tools`, `remote_screen`. Each takes `computer` as its own argument; none is loaded up front (agents search for them). The agent's
own tools stay on; a plan thread, and a bot under an access ceiling, get the read tools only.

- **Paths** are full paths on that computer, written back as `computer:/path` in every result and error. A path with
  `vps:` inside it is refused with how to call it; a missing or unknown computer too (`remote_path_mixed`).
- **Files**: inside a granted folder by name and by where it really is (links followed), never Codync's data folder
  (but for the worktrees made there for the bot's own threads), the user's credentials (the sandbox's private paths),
  or a change under `.git` or to anything the shell's sandbox locks in the folder (the hooks folder and config files
  git names, `.husky`, `.vscode`, `.envrc`, `.claude`, …: they would run on that computer's next `git`, editor or agent
  start, outside any sandbox). A copy writes each file to its own partial file beside it, never through a link. `remote_read` numbers lines (2,000 from an offset, 256 KiB), sends images (scaled to
  1,568 px), describes binaries; `remote_write` at most 1 MiB, keeping the file's mode; `remote_glob` and
  `remote_grep` follow `.gitignore` and skip `.git`.
- **Commands** (`remote_bash`): run on that computer in a granted folder, as its user, **in the sandbox** where that
  computer has one, unless the user turned the grant's sandbox off there ([the grant](#the-grant);
  `sandbox::remote_shell`: the system read-only, the granted folders writable, git's hooks and config locked, secrets
  in the environment dropped, Codync's data and the credentials hidden, network on). Each job keeps how it started
  (`jobs::Isolation`: sandboxed, unavailable here, or off by the user's choice). Output
  over 30 000 characters keeps its first and last 15 000. Past its `timeout` (2 min by default, at most 10) or with
  `background`, the command goes on as a **job** the bot reads and stops with `remote_job`; a job nobody read for a day
  stops, and every job of a bot stops when its grant loses shell or any folder the job's sandbox was started with,
  and every job it started with the sandbox off stops when the sandbox is turned back on.
  Cancelling the tool stops the command; a lost connection leaves it running as a job.
- **Copy** (`remote_copy`): a file or folder between this computer and another, or two others, in 160 KiB pieces (at
  most 2 GiB and 20 000 files a copy, 30 minutes); written beside the target and renamed into place when whole. A
  folder's git-ignored entries, links and `.git` are left out and the answer names the first 20 (each copies by its own
  path, but for `.git` and, on another computer, a link leading out of the granted folders); Codync's data and the
  user's credentials, with any link in or to them, and empty folders in it are left out unnamed. A source that is
  missing or can't be read whole fails the copy. One that fails partway (a file that can't be read, or that the target
  refuses) keeps the files already copied.

### What the agent is told

Every session's instructions carry the same paragraph naming the remote tools (`remote_work::notice::brief`), and an
outside app's sandboxed thread lists them as its bot's chat does, though the host refuses its calls
(`sandbox::Grant::allows`). What
the computers let this bot do reaches it only as a note at the start of the next turn after it changed: a
`<warm_patch kind="computers">` listing each computer, its grants and folders (and, while it is off, that its
commands run without the sandbox), and what changed (`notice::due`, kept
per session as told; told again after a compaction). Nothing is said until some computer grants something. The home computer
keeps what each computer allows (asked by `remote_computers`, `botComputers` and every tool call), and a computer
whose user changes a grant tells the bot's home at once (`granted`, from `remote_work::grant_changed`), which asks it
again; turn start itself asks no computer. Each
such note is a `notice::Due` (its text, and what to keep as told under which key, once its prompt went out), the shape
the shared warm patch takes (the cold rebase plan, [#1299](https://github.com/leepokai/Codync/pull/1299)): a thread's
`<remote_project_instructions>` goes the same way. When the cache is cold and nothing runs, a **cold rebase** may later
fold what the warm patches said into the instructions; until it is built, they stay appended.

## Asking for a grant

A device that doesn't reach the remote computer (the bot's Computer tab on the home computer, `setBotComputer`) asks
it with a `request` call. Asking for no more than the bot has (a toggle lowered, a folder dropped, the sandbox turned back on) applies at
once (the sandbox back on applies at once even when the same request also asks for more, which then waits); anything more, the sandbox turned off included, becomes an **Allow card** in the chat of that computer's lead bot (a stored action of kind
`remoteGrant`, so every client shows it and it survives a restart): "lead on laptop asks to use this computer: Files,
Shell", with what each grant gives (each folder as where it really is, so a link shows the place it leads to; Allow gives nothing when it leads elsewhere by then, or when the request is from before an update that changed what a card says, and the chat says why; with the sandbox off, "No sandbox" and what that lets its commands reach). It waits up to a day; a new request from the same bot replaces the old one; at
most 20 wait at once (a request is saved before it answers, so two quick ones never both wait). Nothing is granted
until someone allows it there: a computer never grants itself. The bot's name on the card is what its computer says it
is, so allow only what you'd let every bot of that computer do. A request is for one bot, by its address name (letters,
digits, `-` and `_`; anything else is refused as `bad_name`): a grant to all of a computer's bots (`*`) is only set there.

## The bot's other computers

Methods on the home computer, for the bot's Computer tab on every client (`remote_work/bot_computers.rs`):
`botComputers {botId}` (`{inNetwork, computers: [{computer, online, reach, allowed, pending, computerUse,
sandboxSupport, sandboxGaps, os, version, jobs}]}`, `allowed` and `pending` with `sandbox`, `sandboxSupport` `full` /
`partial` / `unsupported` or missing from a computer too old to take the switch, asked of each computer now, `reach` `ready` / `tooOld` / `away`), `setBotComputer {botId, computer, on,
files?, shell?, screen?, sandbox?, folders?}` (keeps what it doesn't name; off, or every toggle off, revokes), `stopRemoteWork
{botId, computer, id}`, `remoteBrowse {botId, computer, path?}`. The answers are kept per bot (kv
`bot_computers.<bot>`) to list a computer that's away, and a `botComputers` event tells open clients when a row
changed.

## Threads in a folder on another computer

`add_task`'s `folder` and `startThread`'s `setup.remote {computer, path}` may name a folder on another computer
(`vps:/srv/app`) the bot may use there. The thread still runs here, in the bot's folder; its first prompt says where
its work is (`<codync_note kind="remote_folder">`). Without `place: worktree` it works in the folder itself (the
bot's worktree mode doesn't reach another computer); the desktop's New worktree and a bot's `add_task` ask for one,
while the phones have no place picker for any folder yet, so a thread they start there works in the folder itself.
With `place: worktree`, **that computer** makes the worktree (the
`worktree` op, the same code as a local thread's, under its own worktrees folder), the bot's grant covers it while it
covers the folder it was made from, and when the task ends it is looked over there: gone when untouched, kept with its
branch otherwise. An away computer is asked again every 30 minutes for up to a month (kv `remote_unsettled`), so
the worktree isn't left in use there; work that follows the task (`after`) goes on in the same folder and worktree
on the other computer, and looks it over when it ends. At each turn's start the folder's `AGENTS.md` /
`CLAUDE.md` (up to the granted folder, 32 KiB in all; longer ones named to read with `remote_read`) and its skills
reach the agent as `<remote_project_instructions computer path>`, only when they changed (5 s at most; an away
computer is skipped). A `.mcp.json` there is never run.

## Another computer's screen

With the `screen` grant, `remote_screen_tools {computer}` lists that computer's own computer tools (they differ by
OS) and `remote_screen {computer, tool, args}` calls one: that computer runs it with its own computer use
(`screen::computer_elsewhere`: its driver, on a Mac its Codync Screen), never `type_login` (saved logins stay on the
bot's own computer). It works only while that computer reports `computerUse` (its computer access set up there);
`remote_computers` says so otherwise.

- **The lock** is that computer's, as for its own bots: one session at a time, each chat of the caller (the bot's
  own or a thread's, its id sent as `chat`) held as `<bot>/<chat>@<its computer's network key>` and shown to that computer's users as "lead on laptop is using this computer"
  (the screen state's `agentName`). Its turn runs elsewhere, so its hold lapses 20 s after its last call, and its home
  computer gives it back at once when the turn ends (`screen_release`, from `Hub::end_turn`, to each computer whose
  screen the turn called, failed calls included); that chat's next screen call waits for those releases to be
  answered, so a late one never frees its new hold. A call waits up to 2
  minutes for another session there, and never acts once its caller cancelled it (before it arrived too) or its grant lost `screen`
  meanwhile (checked while it waits and again once it has the screen). A phone taking over that screen leaves it the tools that only look.
- **A grant that loses `screen`** gives the screen back if that bot held it (`remote_work::recheck`, with its jobs).
- **Screenshots** travel as the call's data (an answer frame holds at most 1 MiB), the images put back in place at
  home. A plan thread may look, never act.

## Limits

- **An away computer takes up to `AWAY_WITHIN` (24 s) to show as away**, not an instant failure: a kept connection
  gets 4 s to answer `Started` (else it is stale and dropped), then one new dial of up to 10 s and 10 s to open the
  stream. Measured on two hosts on one Mac: 10 s with no kept connection, 14 s right after a call kept one.
  `remoteGrantsThere` waits 30 s (`ASK_GRANTS_FOR`, tested to stay above `AWAY_WITHIN`), the CLI 5 s more.
- **Saved grants that can't be read grant nothing and block changes**: every bot reads no grant, and every
  `setRemoteGrants`, a bot's revoke and pruning are refused, so what was saved is never written over. Nothing
  in the apps or the CLI clears it; the kv value `remote_grants` has to be fixed or removed by hand.
- **A retry with the id of a call still running is refused** ("a call with this id is already running"); once it
  finished, the answer of a call that changed something (write, edit, put, bash, revoke, worktree) is kept 10 minutes
  (`KEEP_ANSWER`) and a retry gets it back without doing it again.

- **A client that doesn't know the sandbox switch turns it back on**: `setRemoteGrants` and a request without `sandbox`
  read as on (the safe side), so an older app or home host that changes another toggle there also stops the jobs
  started without the sandbox. Only computers that answer `sandboxSupport` get the switch.

## Analytics

`remote_call`, `remote_call_served`, `remote_grant_changed`, `remote_grant_refused`, `remote_sandbox_changed`, `remote_path_mixed`, `bot_computer_changed`,
`remote_folder_used`: [analytics events](../reference/analytics-events.md). Never a path, a command or a name.
