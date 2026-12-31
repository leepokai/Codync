---
description: Read before you write the policy an outside source's agent runs under in the Codync sandbox (folders, locks, environment, what each OS can hold). Not built.
---

# Codync sandbox: the rules for outside sources

Not built: the policy behind [outside sources](outside-sources.md), a part of [the plan](../codync-sandbox.md).

The rules are the existing `codync-sandbox` `Policy` (`host/crates/sandbox/src/policy.rs`): `writable`, `locked`,
`hidden`, `readable` (reopens a path inside a hidden one), `network` and `env`. The precedence is the crate's:
**locked > writable / readable > hidden > the defaults** (everything readable, nothing writable). Nothing new is
invented below. A new `Profile::Outside` joins `PlanReadOnly` and `SideReadOnly` in `host/src/sandbox/`, and is built
the way `policy.rs` builds the plan policy today.

## Contents

- [Layers](#layers)
- [Paths](#paths)
- [Network](#network)
- [Environment](#environment)
- [What the user can set](#what-the-user-can-set)
- [When something is blocked](#when-something-is-blocked)
- [Per OS](#per-os)
- [Proving the rules](#proving-the-rules)

## Layers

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

## Paths

What an outside thread (`Profile::Outside`) gets. "Floor" means it holds for every profile.

| Path | Outside thread | Why |
|---|---|---|
| The thread's folder: its worktree, or the project when there is no worktree | **writable** | the work itself |
| The project's main checkout, when the thread has a worktree | readable | other threads' work stays theirs |
| The git common dir (`.git`) | **writable**; `hooks` and `config` **locked** (floor) | commits and branches need it; hooks and config would run code later as the user |
| Agent and editor files in the project (`.claude`, `.codex`, `.mcp.json`, `.vscode`, `.envrc`, …, `PROJECT_LOCKED`) | **locked** (floor) | they configure the user's next session |
| The bot's own folder (`bots/<id>`) | **writable**; its instructions, `MEMORY.md` and memory notes **locked** | outside text must not rewrite the bot's later behavior |
| The home folder and everything else not listed | readable | [decided 3](decided.md); narrowing it is open (D27) |
| `/tmp`, `$TMPDIR` (`temp_folders()`) | **writable**, with `TMPDIR` set to a folder of the thread's own inside it | agents and builds need temp; a private `TMPDIR` keeps most tools out of each other's files |
| The agent's own state (`~/.claude`, `~/.codex`, … from `footprint.rs`) | **writable**; its settings, hooks, MCP, skills and rules files **locked** (floor) | sessions, transcripts and token refresh write there |
| The agent's login (`~/.claude.json`, keychain items) | readable / reachable | the agent must sign in; listed under [what the sandbox doesn't stop](outside-sources.md#what-the-sandbox-doesnt-stop) |
| Package caches | a private cache per sandbox: npm (`npm_config_cache`, built), pip (`PIP_CACHE_DIR`), Go (`GOMODCACHE`, `GOCACHE`), Gradle (`GRADLE_USER_HOME`), Cargo (`CARGO_HOME`, with `RUSTUP_HOME` and `PATH` left pointing at the user's toolchains); the user's shared caches readable | a shared cache written from outside could plant code the user's next build runs |
| `~/.ssh` | **hidden** (floor); `known_hosts` and `config` readable | private keys |
| `~/.aws`, `~/.azure`, gcloud, `.kube`, `.docker`, `.netrc`, `.npmrc`, `.pypirc`, `.gnupg`, browser profiles, … (`CREDENTIALS`) | **hidden** (floor) | credentials |
| The macOS keychain, the Linux secret service | reachable | the agent's own login lives there (Claude Code on macOS); listed as a gap |
| Shell rc files (`SHELL_RC`) | **hidden** (floor) | they may hold secrets, and they run on every new shell |
| `HOME_LOCKED` (`.gitconfig`, `.config/git`, LaunchAgents, autostart, systemd user units) | **locked** (floor) | they run code later as the user |
| Other bots' folders | **hidden** (inside the data folder) | another bot's memory and files aren't this source's |
| Codync's data folder | **hidden** (floor), except the parts an agent needs to run (`agents`, `node`, `shims`, `skills`, …, as revealed today) and the no-bot thread's own folder | the host token, the database, other bots |
| Daemon sockets (Docker, containerd, Podman, Colima, OrbStack, Lima) | **hidden** (floor) where the OS can hide a socket by path | a daemon socket is root on the machine |

## Network

The first version limited nothing ([decided 7](decided.md)). Since 2026-12-20 a bot in Codync's sandbox has a
[network choice](../../features/codync-sandbox.md#a-bots-network): the allowlist proxy, what each OS can hold and the card
on a blocked domain ([decided 11](decided.md)).
For outside sources the list would start with the agent's API hosts (from its footprint), the package registries the
user turns on (npm, crates.io, PyPI, Go, Maven) and `github.com` for git over HTTPS (D34); a domain off the list is held
and asked about whatever the agent's mode (Claude Code's own `allowedDomains` lets Bypass through). IP literals are
refused unless listed.

## Environment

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

## What the user can set

v1 lets the user add and remove **writable folders**, per bot and for the no-bot box. Nothing else:

- No hidden paths of their own yet (`.env` in the project): this comes with the network allow list, since hiding a file
  matters most once it can't be sent anywhere. It's also refused by bubblewrap and MXC inside a writable folder when
  the file doesn't exist yet.
- No unlocking and no unhiding: the floor is the promise the disclosure makes.
- No network or env rules until the proxy exists.

Stored as `BotConfig.sandbox: {outside: Sandboxed | NotIsolated | Off, scope: Outside | All, writable: Vec<PathBuf>}`
(this page's shape; [3a](../codync-sandbox.md#3a-the-field-and-writable-folders) was built with another, and how the two
fit is open, D12; the no-bot box keeps the same field on its own config). A path is untrusted input (registry JSON is untrusted). The
host checks it when it is saved and again when each policy is built:

- absolute and canonical (symlinks resolved), an existing folder;
- not `/`, not the home folder itself, not a system folder (`/System`, `/usr`, `/bin`, `C:\Windows`, `Program Files`);
- neither inside nor containing Codync's data folder, a floor-hidden path or another bot's folder;
- at most 16 folders (3a was built with 32: open, D12);
- set only through the host API by the user's own clients. A bot's own tools (the `manage` server included) and MCP
  apps can't change any bot's sandbox (refused `sandbox_setting_not_allowed`).

## When something is blocked

- **The agent** gets the OS's own error (`Operation not permitted`, `Read-only file system`, `Access … is denied`).
  An outside turn's prompt carries a `<sandbox>` note from `host/src/prompt`: the folders it may change, that
  everything else is read only, and that it should say what it couldn't do rather than look for another way.
- **The user**: the thread shows a notice when a blocked write is seen, quietly, once per thread. The tool result
  carried one of those errors in a sandboxed turn: "This thread couldn't write `~/.config/foo`: outside the folders
  sandboxed work may change." The notice has a link to the bot's Sandbox settings. Locks put back after a turn keep
  today's notice (`sandbox_lock_restored`).
- **No card that widens it** for files. (A blocked network domain does get a card, decided 2026-12-17 in
  [decided 11](decided.md): a connection can be held while the user answers, a file write can't; folder
  access stays with [D4](open-decisions.md).) Escalation was [decided](decided.md) out (decided 6). For outside text in
  particular, a "let it write there?" card is what a prompt injection would aim for: the text asks for the write, the
  card asks the user, and the user approves a request they didn't write. Instead, a folder is added from the
  settings, by the user, deliberately, and takes effect from the thread's next turn.
- **PostHog**: `sandbox_blocked` with `profile`, `kind` (`write`, `read`, `socket`, `network`) and `agent`, never the
  path.

## Per OS

From [codync-sandbox](../../features/codync-sandbox.md#the-crate)'s capability table, applied to these rules:

| Rule | macOS (Seatbelt) | Linux (bubblewrap) | Linux (Landlock) | Windows (MXC) |
|---|---|---|---|---|
| Wide read, hidden floor | yes | yes | yes | yes |
| Writable folders | yes | yes | yes | yes |
| Locks inside writable folders (git hooks, agent settings, bot memory) | kernel-blocked | existing paths blocked, missing ones restored after the turn | restored after the turn | existing paths blocked, else restored |
| A hidden path inside a writable folder | yes | refused if missing or behind a symlink | refused if missing | refused |
| Daemon sockets hidden | yes | yes | **no** | **no** (named pipes) |
| Network allow list (as [built for bots](../../features/codync-sandbox.md#a-bots-network)) | yes | yes | not offered | not offered |
| The no-bot own folder (inside the data folder) | yes | yes | yes | **no**: MXC refuses a folder inside the data folder |

A rule the OS can't hold makes the probe `Partial` with that gap listed in the setting, as the plan thread probe does
today. Restoring after the turn counts as holding a lock, as it does for plan threads. Two gaps change what runs:

- Landlock can't hide daemon sockets. An outside turn there is `Partial`, listed as "Docker and similar daemons are
  reachable".
- Windows can't sandbox a no-bot own folder inside the data folder. Windows moves no-bot own folders out of it
  (D32).

## Proving the rules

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
