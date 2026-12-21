# Sandbox for outside sources

**Status: planned**, not built: the outside-source part of the [Codync sandbox plan](codync-sandbox.md), and the
boundary [trust domains](trust-domains.md) stand on. Its decisions, decided and open, are in that plan's
[decided](codync-sandbox.md#decided) list and [open decisions](codync-sandbox.md#open-decisions) (D10, D12 to
D34); what is built is in [Codync sandbox](../features/codync-sandbox.md).

**Changed 2026-12-17 (the maintainer): the Codync sandbox is off by default for every bot and every thread, outside
apps' and other outside sources' threads included** ("統一我的 sandbox 不論是不是外部 app 都預設是關";
[decided 10](codync-sandbox.md#decided)). It reverses the owner's first direction (2026-12-15), that a thread an
outside app opens almost certainly runs in the sandbox, on by default. The setting is one field per bot, Off / Codync
sandbox / the agent's own sandbox ([decided 9](codync-sandbox.md#decided)). This page describes how an outside
source's turn runs where the user turned the Codync sandbox on. Decided on 2026-12-20: #1036 stays, as
a per-bot setting that is on by default and can be turned off ([decided 13](codync-sandbox.md#decided)). Still open: how
this page's Sandboxed / Not isolated / Off choices fit the one field (D12), and the rule that an outside source may
ask nothing (Allow) only on a bot with some sandbox on (D10).

Sources of truth (read them first): [Codync sandbox](../features/codync-sandbox.md) (the crate, plan threads,
Windows), [permissions](../architecture/permissions.md) (levels, ceilings, outside sources),
[MCP access](../features/mcp-access.md), [codync-network ceilings](../features/codync-network.md#ceilings-auto-and-ask),
[trust domains](trust-domains.md). How Codex and Claude Code compare is in
[the study](codync-sandbox-upstream.md#codex-and-claude-code-for-outside-sources-2026-12-14).

## Principle: the source decides, not the level

Changed 2026-12-17: the sandbox is off by default (above), so this principle holds
only on a bot where the user turned the Codync sandbox on. There, whether a turn runs in the sandbox depends on where
its text comes from, not on its level:

- Text from outside this computer (an app, a session, a cloud assistant, another computer) runs in an agent process
  inside the sandbox, at every level, Allow included.
- The level only sets the ceiling: whether the agent asks first, and which host tools it may call
  ([permissions](../architecture/permissions.md#levels)).
- This is how Codex combines its two settings: `workspace-write` with approval `never` asks nothing and still runs
  inside the sandbox.

Example: app X is at Allow on bot A. Its thread runs in Bypass and asks nothing. Changing the project's files works;
`rm -rf ~/Documents` fails.

## The bot's Sandbox setting

| Setting | Default | Example |
|---|---|---|
| **Outside sources** (one choice of three): **Sandboxed**, **Not isolated**, **Off** | Was Sandboxed. Since 2026-12-17 the Codync sandbox is off by default ([decided 10](codync-sandbox.md#decided)); that isn't this row's **Off**, the gate that refuses outside sources. Which of the three choices the new default maps to is open (D12) | Off: app X can no longer make this bot act, only list and read. Not isolated: app X's threads run as today, outside the sandbox |
| **Also on this computer** (outside only / everything) | outside only | everything: your own chat and threads may change only the listed folders too |
| **Writable folders** | the bot's project and its own folder (listed, not removable); more can be added | add `~/notes` so the bot can keep notes |
| Locked (not settable) | git hooks and config, agent settings, editor tasks, login items; for an outside turn also the bot's memory and instruction files | an app's thread can't change `.git/hooks/pre-commit` or the bot's `MEMORY.md` |
| Hidden (not settable) | Codync's data folder, `~/.ssh`, `~/.aws`, shell rc files and the rest of today's list | `cat` on a file in Codync's data folder fails in an outside thread |
| Network | no switch until the proxy; the section says "network isn't limited yet". With the proxy, a blocked domain asks with a card ([decided 11](codync-sandbox.md#decided)) | — |
| Probe | full / partial (its gaps listed) / unsupported (with the reason; the switch disabled) | "This Linux computer has no bubblewrap: sudo apt install bubblewrap" |

## By source

| Source → where it enters | Policy (Sandboxed) | Off |
|---|---|---|
| An app (Ask, Auto or Allow) → `thread_launch` | the outside profile: the thread's folder and its `.git` writable, plus the user's folders; a token scoped to the thread | refused (`sandbox_off`); Read still works |
| An app → `message_bot` | the whole two-bot conversation (`groupchat-*`, its own process) runs the outside profile | refused |
| An app, even at Allow → `thread_send` to a thread of this computer | that thread has no sandbox | refused, until [trust domains](trust-domains.md#the-one-rule) deliver it under the app's level ([open](trust-domains.md#open-decisions) for Auto) |
| A session without a token | as an app | refused |
| A cloud assistant (a thread or a letter) | as an app | refused |
| Another computer's bot → a request | the conversation runs the outside profile; the ceiling follows the network rule | refused; the letter returns `sandbox_off` |
| A thread an outside conversation adds with `add_task` (Allow only) | inherits the outside profile and domain | — |

Cases:

- **Allow from outside**: no ceiling (Bypass, any mode) and still in the sandbox. This goes further than the
  app-thread sandbox in #1036, which covers app threads below Allow.
- **Unsupported computer, or an agent with gaps** (Hermes, Cline, Devin, Amp, Junie, Cortex): the switch is locked
  with its reason and the bot takes no outside work. The caller gets the reason ("bot A's agent (Hermes) can't run in
  the sandbox"). A fallback chain skips such an agent for an outside turn. Cursor and custom-command agents are
  unverified, not gaps: allowed, listed under "partial". This would replace #1036's "Auto falls back to Ask", which stays for now ([decided 13](codync-sandbox.md#decided)).
- **A turn from `message_bot`**: the conversation has its own actor, process and session, so it can run sandboxed
  while the bot's own chat doesn't. `Profile::of_in` knows only threads today and needs the conversation case.
  Because the domain decides, a ceiling that moves from Ask to Allow mid-conversation needs no restart. Your own
  words in that conversation run in the sandbox too, as every turn there runs under its ceiling today. The
  conversation's token needs a new grant: answer this peer (`message_bot` `replyTo`), `add_task` to its own box at
  Allow, nothing else (to design).
- **This computer's chats and threads**: untouched under "outside only". Plan threads are always read only.

## Rule design

The rules are the existing `codync-sandbox` `Policy` (`host/crates/sandbox/src/policy.rs`): `writable`, `locked`,
`hidden`, `readable` (reopens a path inside a hidden one), `network` and `env`. The precedence is the crate's:
**locked > writable / readable > hidden > the defaults** (everything readable, nothing writable). Nothing new is
invented below. A new `Profile::Outside` joins `PlanReadOnly` and `SideReadOnly` in `host/src/sandbox/`, and is built
the way `policy.rs` builds the plan policy today.

### Layers

A turn's policy is four layers stacked in order. A later layer may only add `writable` paths, and every path it adds
is still checked against the floor. `hidden`, `locked` and `env` drops only ever grow.

| # | Layer | Set by | What it may do | Example |
|---|---|---|---|---|
| 1 | **Floor** | Codync, fixed | hide, lock, drop env; nothing above loosens it | Codync's data folder, credentials, shell rc and daemon sockets hidden; git hooks/config, agent settings and login items locked; secret env dropped |
| 2 | **Source profile** | the turn's source | the base `writable` set, plus locks for that source | `Outside`: the thread's folder and git dir writable, the bot's memory and instruction files locked. `PlanReadOnly`: nothing of the user's writable |
| 3 | **Bot / box setting** | the user, per bot (or the no-bot box) | add writable folders | bot A's setting adds `~/notes` |
| 4 | **Later: user rules** | the user | v1 has none ([user settings](#what-the-user-can-set)) | (planned) hide `.env` in the project |

How they merge:

- **Writable is a union**, then every lock and hidden path of layers 1 and 2 applies inside it. Example: bot A adds
  `~/notes`. An outside thread can write `~/notes/today.md`, but not `~/notes/.git/hooks/pre-commit`
  (`PROJECT_LOCKED` applies inside every writable root).
- **A lock beats a writable path.** Example: the bot's own folder is writable for an outside thread, but its
  instruction files are locked by the `Outside` profile, so `echo … >> AGENTS.md` there fails.
- **A floor-hidden path can't be made writable.** In the crate a writable path reopens a hidden one, so layer 3 must
  not reach the floor. Validation refuses it when the setting is saved. Example: adding `~/.ssh` is refused: "Codync
  keeps this folder hidden from sandboxed work".
- **A narrower source wins over a wider setting.** `PlanReadOnly` ignores layer 3 altogether: a plan thread writes
  nothing of the user's, whatever the bot lists.

### Paths

What an outside thread (`Profile::Outside`) gets. "Floor" means it holds for every profile.

| Path | Outside thread | Why |
|---|---|---|
| The thread's folder: its worktree, or the project when there is no worktree | **writable** | the work itself |
| The project's main checkout, when the thread has a worktree | readable | other threads' work stays theirs |
| The git common dir (`.git`) | **writable**; `hooks` and `config` **locked** (floor) | commits and branches need it; hooks and config would run code later as the user |
| Agent and editor files in the project (`.claude`, `.codex`, `.mcp.json`, `.vscode`, `.envrc`, …, `PROJECT_LOCKED`) | **locked** (floor) | they configure the user's next session |
| The bot's own folder (`bots/<id>`) | **writable**; its instructions, `MEMORY.md` and memory notes **locked** | outside text must not rewrite the bot's later behavior |
| The home folder and everything else not listed | readable | [decided 3](codync-sandbox.md#decided); narrowing it is open (D27) |
| `/tmp`, `$TMPDIR` (`temp_folders()`) | **writable**, with `TMPDIR` set to a folder of the thread's own inside it | agents and builds need temp; a private `TMPDIR` keeps most tools out of each other's files |
| The agent's own state (`~/.claude`, `~/.codex`, … from `footprint.rs`) | **writable**; its settings, hooks, MCP, skills and rules files **locked** (floor) | sessions, transcripts and token refresh write there |
| The agent's login (`~/.claude.json`, keychain items) | readable / reachable | the agent must sign in; listed under [what the sandbox doesn't stop](#what-the-sandbox-doesnt-stop) |
| Package caches | a private cache per sandbox: npm (`npm_config_cache`, built), pip (`PIP_CACHE_DIR`), Go (`GOMODCACHE`, `GOCACHE`), Gradle (`GRADLE_USER_HOME`), Cargo (`CARGO_HOME`, with `RUSTUP_HOME` and `PATH` left pointing at the user's toolchains); the user's shared caches readable | a shared cache written from outside could plant code the user's next build runs |
| `~/.ssh` | **hidden** (floor); `known_hosts` and `config` readable | private keys |
| `~/.aws`, `~/.azure`, gcloud, `.kube`, `.docker`, `.netrc`, `.npmrc`, `.pypirc`, `.gnupg`, browser profiles, … (`CREDENTIALS`) | **hidden** (floor) | credentials |
| The macOS keychain, the Linux secret service | reachable | the agent's own login lives there (Claude Code on macOS); listed as a gap |
| Shell rc files (`SHELL_RC`) | **hidden** (floor) | they may hold secrets, and they run on every new shell |
| `HOME_LOCKED` (`.gitconfig`, `.config/git`, LaunchAgents, autostart, systemd user units) | **locked** (floor) | they run code later as the user |
| Other bots' folders | **hidden** (inside the data folder) | another bot's memory and files aren't this source's |
| Codync's data folder | **hidden** (floor), except the parts an agent needs to run (`agents`, `node`, `shims`, `skills`, …, as revealed today) and the no-bot thread's own folder | the host token, the database, other bots |
| Daemon sockets (Docker, containerd, Podman, Colima, OrbStack, Lima) | **hidden** (floor) where the OS can hide a socket by path | a daemon socket is root on the machine |

### Network

v1 doesn't limit the network ([decided 7](codync-sandbox.md#decided)). The allowlist proxy, what each OS can hold and
the card on a blocked domain ([decided 11](codync-sandbox.md#decided)) are [3b](codync-sandbox.md#3b-network-allowlist).
For outside sources the list would start with the agent's API hosts (from its footprint), the package registries the
user turns on (npm, crates.io, PyPI, Go, Maven) and `github.com` for git over HTTPS (D34); a domain off the list is held
and asked about whatever the agent's mode (Claude Code's own `allowedDomains` lets Bypass through). IP literals are
refused unless listed.

### Environment

The floor drops what `SECRET_PATTERNS` in `env.rs` matches today: `*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `*CREDENTIAL*`,
`*_API_KEY`, `AWS_*`, `AZURE_*`, `GOOGLE_APPLICATION_CREDENTIALS`, `SSH_AUTH_SOCK`, `GPG_AGENT_INFO`, `DOCKER_HOST`,
`KUBECONFIG` and the rest. The `Outside` profile also drops every `CODYNC_*` the host sets for itself, except the two below. It then puts back:

- `CODYNC_TOKEN`, a token scoped to this thread (`sbx1.<kind>.<id>.<hmac>`, `host/src/sandbox/token.rs`), only in
  Codync's own MCP servers' environment. Its grant lets the thread answer its peer and use the host tools its level
  allows, nothing else.
- The agent's own sign-in and provider variables (`PROVIDER_ENV`, footprint `env.keep`), only for the login the bot
  runs on. Bedrock or Vertex keys come back only when the bot's login uses them.
- `PATH`, `HOME`, `USER`, `SHELL`, `LANG`/`LC_*`, `TERM`, the private `TMPDIR`, the private cache variables above,
  `CODYNC_AGENT_OUTER_SANDBOX=1` (`footprint::OUTER_SANDBOX`: the agent's own sandbox stays off, since Seatbelt can't
  nest), and the proxy variables once there is a proxy.

Example: the user exported `GITHUB_TOKEN` for their own scripts. An outside Claude Code thread doesn't see it. A
Copilot thread sees it only because Copilot signs in with it (`footprint` keeps it for Copilot alone).

### What the user can set

v1 lets the user add and remove **writable folders**, per bot and for the no-bot box. Nothing else:

- No hidden paths of their own yet (`.env` in the project): this comes with the network allow list, since hiding a file
  matters most once it can't be sent anywhere. It's also refused by bubblewrap and MXC inside a writable folder when
  the file doesn't exist yet.
- No unlocking and no unhiding: the floor is the promise the disclosure makes.
- No network or env rules until the proxy exists.

Stored as `BotConfig.sandbox: {outside: Sandboxed | NotIsolated | Off, scope: Outside | All, writable: Vec<PathBuf>}`
(this page's earlier shape; [3a](codync-sandbox.md#3a-the-field-and-writable-folders) proposes another, and which one
holds is open, D12)
(the no-bot box keeps the same field on its own config). A path is untrusted input (registry JSON is untrusted). The
host checks it when it is saved and again when each policy is built:

- absolute and canonical (symlinks resolved), an existing folder;
- not `/`, not the home folder itself, not a system folder (`/System`, `/usr`, `/bin`, `C:\Windows`, `Program Files`);
- neither inside nor containing Codync's data folder, a floor-hidden path or another bot's folder;
- at most 16 folders (3a proposes 32: open, D12);
- set only through the host API by the user's own clients. A bot's own tools (the `manage` server included) and MCP
  apps can't change any bot's sandbox (refused `sandbox_setting_not_allowed`).

### When something is blocked

- **The agent** gets the OS's own error (`Operation not permitted`, `Read-only file system`, `Access … is denied`).
  An outside turn's prompt carries a `<sandbox>` note from `host/src/prompt`: the folders it may change, that
  everything else is read only, and that it should say what it couldn't do rather than look for another way.
- **The user**: the thread shows a notice when a blocked write is seen, quietly, once per thread. The tool result
  carried one of those errors in a sandboxed turn: "This thread couldn't write `~/.config/foo`: outside the folders
  sandboxed work may change." The notice has a link to the bot's Sandbox settings. Locks put back after a turn keep
  today's notice (`sandbox_lock_restored`).
- **No card that widens it** for files. (A blocked network domain does get a card, decided 2026-12-17 in
  [decided 11](codync-sandbox.md#decided): a connection can be held while the user answers, a file write can't; folder
  access stays with [D4](codync-sandbox.md#open-decisions).) Escalation was [decided](codync-sandbox.md#decided) out (decided 6). For outside text in
  particular, a "let it write there?" card is what a prompt injection would aim for: the text asks for the write, the
  card asks the user, and the user approves a request they didn't write. Instead, a folder is added from the
  settings, by the user, deliberately, and takes effect from the thread's next turn.
- **PostHog**: `sandbox_blocked` with `profile`, `kind` (`write`, `read`, `socket`, `network`) and `agent`, never the
  path.

### Per OS

From [codync-sandbox](../features/codync-sandbox.md#the-crate)'s capability table, applied to these rules:

| Rule | macOS (Seatbelt) | Linux (bubblewrap) | Linux (Landlock) | Windows (MXC) |
|---|---|---|---|---|
| Wide read, hidden floor | yes | yes | yes | yes |
| Writable folders | yes | yes | yes | yes |
| Locks inside writable folders (git hooks, agent settings, bot memory) | kernel-blocked | existing paths blocked, missing ones restored after the turn | restored after the turn | existing paths blocked, else restored |
| A hidden path inside a writable folder | yes | refused if missing or behind a symlink | refused if missing | refused |
| Daemon sockets hidden | yes | yes | **no** | **no** (named pipes) |
| Network allow list (later; [3b](codync-sandbox.md#3b-network-allowlist)'s table supersedes this row) | yes (loopback port) | yes | not offered in 3b | partial in 3b |
| The no-bot own folder (inside the data folder) | yes | yes | yes | **no**: MXC refuses a folder inside the data folder |

A rule the OS can't hold makes the probe `Partial` with that gap listed in the setting, as the plan thread probe does
today. Restoring after the turn counts as holding a lock, as it does for plan threads. Two gaps change what runs:

- Landlock can't hide daemon sockets. An outside turn there is `Partial`, listed as "Docker and similar daemons are
  reachable".
- Windows can't sandbox a no-bot own folder inside the data folder. Windows moves no-bot own folders out of it
  (D32).

### Proving the rules

- **Crate**: `tests/escapes.rs` and `tests/escapes_windows.rs` already try each escape against a policy. Add the
  `Outside` profile's own cases there.
- **Host, one blocked-or-allowed test per rule** (`host/tests/sandbox_outside_e2e.rs`): a stand-in agent
  (`host/tests/fixtures/`) runs inside the real sandbox as an outside thread and tries each row of the path table.
  - It is refused when it reads a file in the data folder, reads `~/.ssh/id_*`, writes the home folder, writes
    `.git/hooks/pre-commit`, writes the bot's `MEMORY.md`, reads another bot's folder, connects to a hidden socket, or
    calls a host method outside its token's grant (HTTP 403).
  - It succeeds when it writes its worktree, commits, writes the private npm and Cargo caches, writes a user-added
    folder, and finds no `CODYNC_*` but the scoped token in its environment.
  - It runs on CI's macOS and Linux runners (bubblewrap, and Landlock with bubblewrap removed) and in the Windows VM.
    Today's host e2e runs with `CODYNC_SANDBOX=off`; this suite turns it on.
- **Validation**: unit tests for every refused folder (`/`, home, data folder, `~/.ssh`, a symlink into the data
  folder, a seventeenth folder).
- **MCP e2e**: `thread_launch` returns its `sandbox` state, and a bot set to Off refuses with `sandbox_off`.

## Threads without a bot

No-bot threads live in a hidden box ("Agents", `host/src/chat/work/plain.rs`), with no bot settings of their own. A
user's thread takes its agent from the user's choice (`lastPlainThread`). An app can open one when its `plain_threads`
allows it, in a folder under its `folders`, or else in an own folder at `<data>/threads/<task>`
([MCP access](../features/mcp-access.md), [work](../features/work.md)).

- **Where the setting lives**: on the no-bot box's own config, the same `BotConfig.sandbox` field a bot has, so
  `Profile::of` reads it the same way. It shows in the computer's settings as "Threads without a bot", with the same
  three choices. Not per thread at launch, and not carried by `lastPlainThread`: a security setting shouldn't follow
  whichever thread came last.
- **An app's no-bot thread** runs the `Outside` profile. Its writable folder is the folder the app gave (checked
  against the app's `folders` as today), else its own folder. Example: app X opens a Codex thread with
  `folder: ~/projects/web`. It may change `~/projects/web` and its `.git` (not `hooks` or `config`). Without a folder
  it may change only `<data>/threads/<task>`, revealed inside the hidden data folder.
- **The user's own no-bot thread** isn't sandboxed by default: it is this computer's ("outside only"). With "also on
  this computer", it runs the `Local` profile in the folder the user picked.
- **The UI**: the computer setting holds it. The New thread page shows a read-only line under the folder chip when an
  app would be sandboxed or refused there ("Apps' threads here run sandboxed"), with a link to the setting. Off, on the
  no-bot box, means apps can't open no-bot threads at all, the same as turning `plain_threads` off for every app.
- **Windows**: MXC refuses a writable folder inside the data folder, so no-bot own folders move to a folder of their
  own outside it (`%LOCALAPPDATA%\Codync\threads`), on every OS for one rule (D32).

## What the sandbox doesn't stop

Stated in the docs and in the setting's disclosure:

- **Files it can read can leave.** The network is open and everything but the hidden list is readable: an outside
  thread can read the project's `.env` and send it with `curl`.
- **`git push` over HTTPS may still work**, through the keychain's credential helper (not checked yet); over SSH it
  doesn't, since the keys are hidden and `SSH_AUTH_SOCK` is dropped.
- **The agent's own login is reachable**: its login file or keychain item, which it needs to run.
- **Shared temp**: `/tmp` stays writable for every sandbox, so two sandboxed threads can see files each other left
  there outside their private `TMPDIR`.
- **The caller isn't inside it.** A session without a token runs outside Codync; the sandbox limits only what outside
  text makes the bot's agent do.
- **Loopback stays open** (the owner's 2026-12-14 call, [Codync sandbox](../features/codync-sandbox.md#host-integration)), and on Landlock and Windows so do daemon sockets.

## Off and Not isolated

The setting has three choices (how they fit the one field and the new default is open, D12). **Sandboxed** runs
outside work as above. **Off** here is the gate, not the sandbox being off: outside sources can't
make the bot act (refused `sandbox_off`, Read still works), and nothing runs unsandboxed. **Not isolated** lets the
user run outside work without the sandbox, as today, after a plain statement of the risk. The plan's defaults for
Not isolated, each open (D12, D21, D22):

- Choosing it shows what it allows, in concrete words: "An outside app's thread will run with your full
  account: it can read and change any file you can, including other projects and keys, and run any command."
- Choosing it asks once more (a system confirmation).
- While chosen, the bot and every outside thread on it show "Not isolated".
- It doesn't widen anything else: outside calls at Auto or Ask keep their ceilings.
- An unsupported computer offers Off and Not isolated only.

## What the MCP API says

Proposed: every call that starts or reaches a turn (`thread_launch`, `thread_send`, `message_bot`) returns
`sandbox: {state: "full" | "partial" | "notIsolated" | "unsupported", reason?}` (a bot set to Off refuses the call) and the `level` the call acts at. Not the
writable or hidden paths: the list is itself information an outside caller doesn't need. `bot_list` carries the same
`sandbox` per bot, so a caller can check before it asks. The tool descriptions say outside work runs sandboxed. A call
on a bot set to Not isolated returns a `warning` saying so.

## Order

1. **#1036** (merged 2026-12-14, stage 0 of [trust domains](trust-domains.md#stages)): app threads below Allow run
   sandboxed by host policy, with no setting; where that can't run, Auto falls back to Ask.
2. **This plan**: the bot's setting, Allow included, conversations, sessions, cloud assistants and other computers;
   unsupported means refused.

## Analytics

`sandbox_outside_turn` (`source`: `app`, `session`, `cloud`, `computer`; `state`; `outcome`: `ran`, `refused_off`,
`refused_unsupported`), `sandbox_setting_changed` (`outside`, `scope`, `writable` count, `box`: `bot` or `noBot`),
`sandbox_setting_refused` (the validation `reason`), `sandbox_blocked` ([when something is blocked](#when-something-is-blocked)),
and the probe's state in `hello`. Never paths.

## Open decisions

In the plan's one list: [open decisions](codync-sandbox.md#open-decisions), "Outside sources" (D12 to D34), with
D10 (no-ask needs a sandbox).
