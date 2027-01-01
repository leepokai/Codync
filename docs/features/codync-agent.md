# codync-agent

Everything Codync knows about the coding agents themselves is one crate: `codync-agent` (`host/crates/agent`, its own
[README](../../host/crates/agent/README.md), mirrored to [leepokai/codync-agent](https://github.com/leepokai/codync-agent)
and published on crates.io). It finds the agents on a computer, installs and starts them, talks ACP to them, turns
what they say into typed events, owns their process trees, gives one agent several logins and reads its plan limits.
It holds **no Codync logic**: no bots, chats, transcripts or settings. The rule for where a line of code goes is
*agent facts in the crate, bot policy in the host*: "Codex's adapter hides a server named like one in
`config.toml`" is a fact; "a bot's servers are called `codync-<name>` then" is policy.

This page lists what the crate does, feature by feature, with where the code is and which host code uses it. Pages
that already cover one part in depth are linked instead of repeated:

| Part | Its page |
|---|---|
| What the apps show for installing, signing in, models, Fast mode and modes | [extensions and agent setup](marketplace.md) |
| More than one login per agent | [login profiles](login-profiles.md) |
| Plan limits in the apps | [usage limits](usage-limits.md) |
| An agent that keeps working through a host restart | [agent shim](../architecture/agent-shim.md) |
| Another agent taking a turn over | [agent fallbacks](agent-fallback.md) |
| Listing processes, and a bot held up by it | [what runs on the computer](codync-agent/what-runs.md) |
| Each agent's bugs and what works around them | [upstream agent bugs](../upstream-agents/README.md) |
| Releasing the crate | [crate releases](../guides/development/releases.md#crate-releases) |

## What the host gives it

`codync_agent::init(Setup { data_dir, exe, http })` runs once at start (`host/src/agent/mod.rs` `init_runtime`),
before any agent does. The first call wins: a process has one data directory.

- `data_dir` (Codync: `~/.codync`, `~/.codync-dev` for the Dev app) holds `registry.json` (the ACP registry's cached
  copy), `agents/<id>/<version>/` (installed registry builds: an archive unpacked or an npm package) and `node/` (Codync's Node.js and the npm CLIs
  installed with it).
- `exe` is the app's own binary, whose `npm` subcommand installs npm agents (`codync-host npm`); without it npm
  agents can't be installed.
- `http` returns the process's one HTTP client, called only when a request goes out, so a run that sends none never
  sets up TLS.

The crate reads two variables of its own: `CODYNC_AGENT_CHECKS=off` (no agent CLI is run to check a sign-in or
usage: the test hosts' default, so a test never starts one on the user's login) and, on Linux, systemd's
`INVOCATION_ID` (a host run by systemd starts its shims in a scope of their own). It sets `CODYNC_AGENT_ACCOUNT` on
an agent that runs on an account, so its helpers know they don't report for the computer's own login.

Cargo features: `usage` (the plan readers, and what `opencode` does in an OpenCode 2 database: whose logins it holds, and
the import of the `auth.json` logins an OpenCode 1.x beside it added later; pulls in `portable-pty` and `rusqlite`, whose
linking is left to the app) and `test-support` (what an app's own tests use: `backends::TestSearchPath`, `shell::python`,
`codex_app::fixture`). The host turns on `usage`, and both in its tests.

## Supported agents

Two lists make up what a bot can run on (`backends::list`, which Extensions shows; an agent picker
lists those with a [login](login-profiles.md) to run on):

1. **The catalog** (`backends/catalog.rs` `HARNESSES`): 30 agents Codync knows by name, each with its CLI names, its
   own ACP mode, its ACP registry entry, an install command, a sign-in command and, for some, a sign-in check.
2. **Every other entry of the [ACP registry](https://agentclientprotocol.com/registry)** (about 40 in all): runnable
   through its registry build, marked `curated: false` (the list puts installed agents first, then catalog before
   registry-only), installed by Codync on first use, signed in by the user. The registry's `github-copilot` entry is left out (the catalog's `copilot` is the same agent).

A bot can also carry its own command (`BotConfig::command`), which runs as it is instead of either
(`agent/bot/launch.rs` `launch_commands`).

**Starts as**: the installed CLI's own ACP mode when it has one, else the registry build named. An agent with both
tries the CLI first and falls back to the build ([starting](#starting-an-agent)). **Sign-in check**: the CLI
command that says whether it is signed in without starting a session. **Accounts**: it can have more than one login
([accounts](#accounts)). **Usage**: it has a plan reader ([plan usage](#plan-usage)). **Own memory**: where its own
memory can be turned off ([own memory](#the-agents-own-memory)).

| Agent (id) | CLI | Starts as | Registry build | Installs with | Sign-in check | Accounts | Usage | Own memory |
|---|---|---|---|---|---|---|---|---|
| Claude Code (`claude`) | `claude` | Codync's adapter | (`claude-acp`: id only) | script | `auth status` | yes | yes | off any launch |
| Codex (`codex`) | `codex` | Codync's adapter | (`codex-acp`: id only) | script | `login status` | yes | yes | stays on |
| Cursor (`cursor`) | `cursor-agent`, `agent` | `acp` | `cursor` | script | `status` | | yes | stays on |
| Pi (`pi`) | `pi` | build | `pi-acp` | npm | | yes | | stays on |
| oh-my-pi (`omp`) | `omp` | `acp` | none | script | | | yes | stays on |
| OpenCode (`opencode`) | `opencode` | `acp` | `opencode` | script (Unix) | | yes | yes | stays on |
| Grok Build (`grok`) | `grok` | `agent stdio` | `grok-build` | script | | | yes | stays on |
| Gemini CLI (`gemini`) | `gemini` | `--acp` | `gemini` | npm | | yes | | one shared, stays on |
| GitHub Copilot (`copilot`) | `copilot` | `--acp --stdio` | `github-copilot-cli` | script, `winget` | | | yes | off any launch |
| Qwen Code (`qwen`) | `qwen` | `--acp` | `qwen-code` | script | | | | off in a folder the app owns |
| Hermes Agent (`hermes`) | `hermes` | `acp` | none | script | | | yes | one shared, stays on |
| goose (`goose`) | `goose` | `acp` | `goose` | script (Unix) | | | | stays on |
| Kimi Code (`kimi`) | `kimi` | `acp` | `kimi-code` | script | | | yes | stays on |
| Factory Droid (`droid`) | `droid` | `exec --output-format acp-daemon` | `factory-droid` | script | | | | stays on |
| Amp (`amp`) | `amp` | build | `amp-acp` | script | | | yes | stays on |
| Kilo (`kilo`) | `kilo` | `acp` | `kilo` | npm | `profile --json` | | yes | stays on |
| Cline (`cline`) | `cline` | `--acp` | `cline` | npm | | | | stays on |
| Auggie (`auggie`) | `auggie` | `--acp` | `auggie` | npm | `account status` | | yes | stays on |
| Mistral Vibe (`vibe`) | `vibe-acp`, `vibe` | build | `mistral-vibe` | script (Unix) | | | yes | stays on |
| DeepSeek Harness (`dsh`) | `dsh` | `--profile acp` | none | npm | | | | stays on |
| Kiro CLI (`kiro`) | `kiro-cli` | `acp` | none | script | | | yes | stays on |
| Devin (`devin`) | `devin` | `acp` | `devin` | script | | yes | | stays on |
| Qoder CLI (`qoder`) | `qodercli` | `--acp` | `qoder` | script | `status -o json` | | | stays on |
| CodeBuddy Code (`codebuddy`) | `codebuddy`, `cbc` | `--acp` | `codebuddy-code` | npm | | | | off any launch |
| WorkBuddy (`workbuddy`) | inside the app | `--serve --acp` | none | the user (the app) | | | | off any launch |
| MiniMax Code (`minimax`) | `mcode` | `acp` | `minimax-code` | npm | | | | stays on |
| Junie (`junie`) | `junie` | `--acp=true` | `junie` | script | | | yes | stays on |
| Google Antigravity (`antigravity`) | `agy` | `acp` (1.5.5 or later) | `antigravity-acp` | script | | yes | yes | stays on |
| Cortex Code (`cortex`) | `cortex` | `acp serve` | `cortex-code` | script | | | | stays on |
| Poolside (`poolside`) | `pool` | `acp` | `poolside` | script | | | | stays on |
| Doubao (`doubao`) | `doubao` | `acp serve` | none | npm | `auth status` | | | stays on |

"script" is the vendor's install script, with a PowerShell one for Windows unless marked Unix (`Install::Script`:
nothing Codync can run on Windows, so the app offers no install there). "npm" is a global package on the computer's
Node, or on Codync's. Every agent speaks **ACP**: Claude Code and Codex through Codync's own adapter, the app's binary
run as `<app> agent-native <claude|codex> <cli>` (a `local` of `{codync} …` in the catalog, `native::run`), which drives
`claude -p` on stream-json and `codex app-server` and is never replaced by a registry build
([native adapters](../architecture/native-adapters.md)); their registry ids stay only as names a bot may carry. `codex
app-server` is also used for [what Codex is asked without a model turn](#codexs-own-api); pi runs through `pi-acp` with
[a launcher of Codync's](#mcp-servers).

`backends::harness_of` and `agent_id` take either name of an agent (`claude` or `claude-acp`), so a bot whose
`backend` is a registry id is still the catalog's agent.

## Finding what is installed

`backends/search_path.rs`. An app started by launchd or from the Dock has a bare `PATH`, so `hydrate_path` builds
the search path from three places and exports it as the process's `PATH` (every agent it starts, and the `npm` and
`node` they need, then resolve the same way):

1. the `PATH` a fresh login would get, first and in its order, so launchd's `/usr/bin:/bin:…` can't put Apple's
   `java`/`python3` stubs ahead of the user's own: on Unix the login shell's (`$SHELL -ilc`, 8 s at most, written
   to a file in a folder only this user can open, as a background job from an rc file can hold a pipe open), on
   Windows the machine's and then the user's from the registry, as Windows orders them (`shell::user_path`;
   unreadable: the `login_path_unreadable` event). Only `CODYNC_PATH_FIRST`'s folders come before it: the e2e
   sandbox's stand-in agent CLIs (`npm run dev -- --cdp`);
2. the process's own `PATH`;
3. the usual install folders: Homebrew, `~/.local/bin`, bun, cargo, volta, asdf, mise, fnm, pnpm, `~/.npm-global`,
   `~/.opencode/bin`, `~/.minimax-code/bin` (MiniMax Code's installer), deno, go, every nvm Node (newest first), and
   on Windows npm's, Node's, oh-my-pi's and Hermes's folders.

Codync's own Node comes last, so the computer's own wins. Only `PATH` is taken from the login shell: its other
variables reach an agent only when the user imports them into a [login profile](login-profiles.md)
(`shell::user_env`). The host runs it at start and again after a setup terminal installs something
(`main.rs`, `agent/term/setups.rs`, `api/host.rs`).

`which` looks a CLI up there (on Windows also as `.exe`, `.cmd`, `.bat`); `installed(id)` is "one of its CLI names
is found". **WorkBuddy** is the exception (`backends/workbuddy.rs`): its CLI is inside the desktop app and is also
named `codebuddy`, so it is looked up only under a WorkBuddy install (macOS and Windows; not offered on Linux).
`list()` leaves out an agent whose CLI doesn't ship for this computer (`catalog::offered`): WorkBuddy off macOS and
Windows, Doubao off macOS arm64, Windows x64 and Linux x64.

`backends::install_info` (the agent's sheet, on the desktop only; `api/marketplace.rs`) says where one agent comes from: the CLI found
(path, `--version`, whether Codync added it) and the registry build (version, whether it is downloaded) that runs it, or
runs in place of one too old (`replacesCli`: `agy`, OpenCode 1.x). It runs for one agent on demand: `--version` is never run for the whole list. An archive counts as
downloaded once its installer marked it finished (`.installed`; a download cut short doesn't), an npm or Python package once
its `.installed` names the package the registry lists now. `registry::Candidate::on_computer` says whether one way to
start an agent downloads nothing first: the host reads an agent's models only in those ways, or when a bot has run on
its build ([model selection](marketplace.md#model-selection)).

## Installing

- **A CLI** (`Harness::install`, `Install::command`): the vendor's script or `codync-host npm install -g <package>`,
  run in a setup terminal by the host ([background installs](marketplace.md#background-installs)).
- **Node.js** (`node.rs`): npm agents and npm adapters need one. A computer with its own uses it. Otherwise
  `node::state()` says `missing` and the user adds Codync's (`codync-host node` → `node::add`): the official build of
  one pinned version, its archive checked against a SHA-256 kept in the source, unpacked into
  `<data dir>/node/<version>`. `node::npm` (`codync-host npm …`) runs npm on the computer's Node, else on Codync's,
  whose global installs go to `<data dir>/node/global` so they outlive a Node update. Older Codync Nodes are removed.
- **A registry build** (`registry.rs`): fetched only when it is tried. The registry JSON is refreshed once a day
  (`refresh_loop`; a failed refresh keeps the cached copy; with none, as on a new host that
  starts offline, it is tried again after 5 s, then twice as long each time, up to every 10 minutes) and is **untrusted input**: an id, version or command
  becomes a path, so each must be one plain path component or a relative path that stays inside its folder. A build
  is one of three kinds (`launch_kind`), tried in this order:

  | Kind | When | What happens |
  |---|---|---|
  | `Download` | the entry has an archive for this platform | fetched over HTTPS only (10 minutes at most), checked against the entry's `sha256` when it gives one, unpacked into `<data dir>/agents/<id>/<version>`, then marked `.installed` |
  | `Npx` | it has an npm package (the registry's `npx` distribution) and `npm` is found | `npm install --prefix <data dir>/agents/<id>/<version> -- <package>` (20 minutes at most), then marked `.installed` with the package; started as its launcher in `node_modules/.bin` (a `.cmd` on Windows), the command npx would pick: the package's only one, else the one named after it |
  | `Uvx` | it has a Python package (the registry's `uvx` distribution) and `uv` is found | `uv tool install --compile-bytecode -- <name>==<version>` (compiled now, not on the first start) with `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR` in `<data dir>/agents/<id>/<version>` (`tool`, `bin`; 20 minutes at most, on the Python uv picks, downloading one if needed, as uvx did), then marked `.installed` with the package; started as `bin/<name>` (`.exe` on Windows), the command uvx runs. [fast-agent 0.10.66](../upstream-agents/fast-agent.md) uses the installed environment's Python directly because two packages supply conflicting launchers |

  Windows on ARM takes the x64 archive when the entry has no ARM one (Windows 11 runs it). One npm install, one uv
  install and one archive download run at a time (a lock each). A build is installed once, the first time it is
  tried, and every later start runs it from its folder without asking npm, uv or the network: `npx -y` asked the npm
  registry about the package on every start (and `uvx` resolved its package again), about 2 s of a Pi bot's 4.6 s start, and couldn't start one offline
  ([#762](https://github.com/leepokai/Codync/issues/762)). An install cut short has no `.installed` and is made again,
  as is one whose registry entry names another package under the same version. A new registry version installs into a
  new folder on the next start. After an install, older versions of that build are removed, except the ones this
  process started an agent from.

  An npm package is a name and a version only (`npm::Spec`: no flag, URL, git, file or alias spec), and its command a
  plain path component; a Python one likewise (`uv::Spec`: `name`, `name==version` or `name@version`, no flag, URL,
  path, extra, range or marker). The registry's Python agents on 2026-12-20: fast-agent (`fast-agent-acp`) and
  [minion-code](../upstream-agents/minion-code.md). A Python wheel has no install script. Source builds run as under
  uvx. npm runs install scripts as under `npx` because 12 of the registry's 22 npm agents need them
  (checked 2026-12-20: a postinstall that fetches the agent's own binary for Cline, Droid, Grok, Kilo, Kimi Code and
  Qoder; `node-pty`, `keytar`, `sharp`, `koffi` or `protobufjs` for Auggie, Bob, Dirac, Gemini, Nova and Qwen), and
  they run as the user, as the agent itself then does. The install runs outside an agent's sandbox, and a sandboxed
  agent can only read `agents/` (`host/src/sandbox/policy.rs`). `agent_build_installed` reports each install
  ([analytics events](../reference/analytics-events.md)).

## Starting an agent

`backends::launch_candidates(id)` returns the ways to start an agent, best first: the installed CLI's own ACP mode
(`Candidate::Ready`), then its registry build (`Candidate::Build`, resolved, which can mean a download, only when it
is tried). An installed CLI that starts never downloads a second copy, except [OpenCode 1.x](../upstream-agents/opencode.md); one that is missing, has no ACP mode or is too
old for it falls through to the build. With neither, the error is `FailureKind::NotSetUp` with the catalog's setup
sentence. The host tries them in order (`agent/bot/launch.rs` `start_first`; `agent/auth/agent.rs` for sign-in
checks and model lists).

Google Antigravity has more checks (`backends/antigravity.rs`, [which server](../upstream-agents/antigravity.md#which-server)):
`agy` counts only from 1.5.5 (`agy --version`, run off the async thread by `launch_candidates_async`), and each
candidate goes through `backends::prepare_launch` (its `--gemini-dir`; an error skips to the next candidate) and,
once started, `backends::check_start` (the official server's `initialize`, and a login `agy` can read). `Server`
(`Custom`/`Cli`/`Registry`) says which kind a candidate is, and `LaunchTrail` reports which one started and why
not the CLI. Sign-in checks and model lists keep its registry build behind `agy` (`backends::checks_fall_back`).

Kimi Code runs on its own `kimi`, else on the registry's `kimi-code` (npm's `@moonshot-ai/kimi-code`, run with `acp`). The registry's
`kimi` is Moonshot's archived Kimi CLI, which also installed a `kimi`: one on the search path whose launcher names the
`kimi_cli` package (`backends/kimi.rs`, the test Kimi Code's installer uses before renaming it `kimi-legacy`) counts
as no Kimi Code, so the agent shows its install hint, a bot runs the `kimi-code` build, and `LaunchTrail` reports
the launch with `fallback: archived`. Kimi Code signs in apart from it (`~/.kimi-code`).

`Acp::spawn(command, cwd, env)` then starts it:

- **Through the shell** (`shell.rs`), so a command with `npx` (a bot's own command) or leading `KEY=value` words just works: `sh -c` on
  Unix, `cmd /c` on Windows. Windows hands the line to `cmd` in a variable (`CODYNC_COMMAND_LINE`), so its quotes
  survive whatever quoting the spawner applies, and lifts leading assignments into the environment, as `cmd` has no
  such syntax.
- **Keys stay off the command line**: `env` is set on the process. An empty value takes a variable away instead of
  setting it.
- **Proxy variables** (`proxy.rs`): the agent's connections to this computer go direct and the rest go through the
  user's proxy. With a proxy in the environment, loopback is added to `no_proxy`. With none, the system proxy
  of macOS or Windows (HTTP and HTTPS, its bypass list plus loopback) is passed on as variables. On macOS Python's
  `urllib` would otherwise read it by itself and send even `localhost` to it, and a system SOCKS proxy then broke every
  Antigravity session; on Windows agents on Node.js, Rust or Go would miss it and have no way out (#1093). Windows' comes
  from the user's Internet Settings (`proxy/windows.rs`), its address wildcards (`192.168.*`) as ranges. The SOCKS proxy itself isn't passed on. It is read when the agent starts, so an agent keeps
  the proxy it started with until its process starts again.
- **Its own process tree** (`process.rs`): see [stopping](#stopping-and-the-process-tree).
- **Refused once the host is stopping**: after `acp::stop_all` no agent starts ("the host is stopping"), as
  `process::exit` would leave it running.

Two agents need more:

- **oh-my-pi** (`acp/first_session.rs`): where it never ran, each `omp acp` process creates its settings database as
  it starts, by check-then-create, so two started at once and one exits. Until that database exists, its starts
  take turns: `first_session::turn(backend)` is held from before the spawn until the session request is answered
  (`Acp::until_session`). One that still loses the race fails as `FailureKind::StartRace`.
- **WorkBuddy** (`backends/workbuddy.rs`): the app ships only its lite bundle, so the process needs
  `CODEBUDDY_FORCE_LITE_WB_BUNDLE=1` (`apply_process_env`) and `--serve --acp`.

**When it quits at start**: the reader keeps the last 24 lines of stderr and hands them over as
`Incoming::Closed { stderr_tail }`. `backends::explain_exit` turns that into the reason on the error: a CLI too old
for its ACP mode is told to update (`catalog::OUTDATED`: DeepSeek Harness 0.1.0, Doubao before 2.38), anything else is the line that
explains it (`acp::stderr_reason`: an error line, else the last one).

## The ACP client

`acp.rs`: JSON-RPC 2.0 on the agent's stdio, written for this crate (no ACP SDK). `Acp::spawn` returns the agent and
a channel of `Incoming`:

| `Incoming` | What it is |
|---|---|
| `Update` | a `session/update`, as a typed event ([events](#events)) |
| `OwnTurn` | the next `Update` tells of [a turn the agent began by itself](chat-messages/own-turns.md#behind-an-answer) |
| `Notification` | any other notification, as sent |
| `Request` | a request from the agent: a permission, a question |
| `Closed { stderr_tail }` | the process ended |

- **Requests to the agent**: `request` (write and wait), `send` (write and get the pending `Answer`, so what is
  written next, a `session/cancel`, reaches the agent after it) and `notify`. What a hung agent doesn't read waits in
  line (`stdin.rs`). `Acp::session(id)` gives a session's controls: `prompt`, `cancel` (`cancel_own` for one turn the
  agent began by itself) and `steer` (`_session/steering`: a message joins the running turn; `Steered` says whether it
  did). `StopReason::of` reads why a turn ended; a reason the crate doesn't know is kept as sent.
- **Requests from the agent** (`acp/request.rs`): a `Request` is answered once (`respond`, `refuse`, `choose` for a
  permission). **Dropped unanswered, it answers by itself**: a permission as `cancelled`, a question
  (`elicitation/create`) as `cancel`, anything else as not supported, so an agent never waits on a request no one
  holds. It holds no agent alive, and its answer is written on a task of its own, so it goes out from a thread
  outside the runtime (a UI dropping a card) too. `Permission::parse` gives the call, the command line it runs, the
  options and, from Codync's Codex adapter, why an approval is on no running call (`UnmatchedApproval`,
  [Codex](../upstream-agents/codex.md)); `Permission::allow` picks the option that allows it once.
- **The inbox is unbounded on purpose**: `session/load` replays a whole history as notifications before its answer,
  while the app waits for that answer. A bounded queue would stall the reader, and the answer with it.
- **What an agent can do** (`acp/capabilities.rs`, from its `initialize` answer): `load`, `resume`, `close`, `fork`,
  `delete`, `system_prompt`, `additional_directories`, `steering`, `tasks` (it reports its background work), its
  name and version, and which `Adapter` it is where the host treats one apart (`Claude`, `Codex`, `Other`).
  `reopen()` says how a session it isn't holding opens again (`resume` first, else `load`), and
  `takes_config_from(folder)` whether it would take agent config (instructions, skills) from a folder given to it in
  `additionalDirectories`: through Codync's adapter Claude Code gets one for its files alone, Antigravity reads its own
  there, and an agent the crate doesn't know counts as reading any. Three quirks are
  facts here too: `never_ends_refused_turns` (OpenCode before 2), `drops_servers` (OpenCode 2.x) and
  `answers_early_stops_late` (Kilo).
- **Failures by kind**: `FailureKind` (`NotSetUp`, `InstallFailed`, `Timeout`, `Exited`, `NoModel`, `ModeMissing`, `StartRace`) is a
  type so analytics count a failure without its text. `RpcError` carries the adapter's own category in one form
  (`data.errorKind`, as Codync's own adapters send Claude Code's and Codex's, CodeBuddy's `data.category`, kept only
  when it is an identifier; OpenCode's `data.errorName`, by the table in `acp/opencode_failure.rs`). From those:
  `needs_sign_in` / `signed_out` (ACP's `-32000`, or an adapter's category, believed over the words), and
  `may_end_session` (an internal error with no category, after which Claude's adapter answers every prompt on that
  session with "session has ended": the host closes it, `agent/bot/lifecycle.rs`). Where an adapter names none,
  `acp/failure_words.rs` [reads the words](agent-fallback/error-words.md), for fallbacks alone.
- **Claude's adapter** (`acp/claude.rs`): `session_meta` builds a session's `_meta` (text appended to Claude Code's
  system prompt, the per-session parts moved to the first message so every session shares one cached prompt, and the
  SDK's options). `background_tasks_meta` is what `initialize` adds to hear about work Claude runs apart from its
  turn; the adapter then leaves out of later messages what it said of a tool call before, and `acp/calls.rs` puts
  it back (the last 256 calls are remembered), so every event reads whole.
- **CodeBuddy and WorkBuddy** (`acp/codebuddy.rs`): a failed prompt comes back as `stopReason: "refusal"` with the
  error hidden in `_meta`; `prompt_result` turns it back into an error, so a sign-in or a fallback follows from it
  as from any other agent's.
- **A Stop Kilo leaves unanswered** (`acp/late_stop.rs`): Kilo can stop a turn cancelled before its first word yet hold
  its prompt's answer for a minute. `Acp::end_late_stop` waits a second for that answer, then ends the prompt as
  `cancelled` once `session/list` shows Kilo took it: [Kilo](../upstream-agents/kilo.md).
- **Kimi Code's compactions** (`acp/kimi.rs`), told in chat text, are read as `compaction_update`s: [Kimi Code](../upstream-agents/kimi-code.md).

### Stopping and the process tree

`Acp::kill` closes the agent's stdin first and gives it 10 s (`EXIT_GRACE`) to exit by itself: Claude Code killed
during an OAuth refresh loses the new refresh token, and the login with it. Its waiting requests fail at once as
`FailureKind::Exited`, not when stdout closes: a process that left the tree can hold stdout open forever.

What is left is ended by `process.rs`, which owns everything the agent started:

- **Unix**: the agent leads a session of its own (`own_tree`), which what it starts stays in even from a process
  group of its own (Codex starts each MCP server in one). Stopping ends every group in the session. Codync's adapters
  start `claude` and `codex app-server` as trees of their own too: an adapter stops its CLI when its input closes, and one
  that is still at it when its time runs out is killed with everything under it, whatever session that runs in. What an
  adapter that died left is ended by [the shim's record](../architecture/agent-shim.md#no-agent-left-behind).
- **Windows**: a job object. The agent starts suspended and is resumed only once the job holds it, so nothing it
  starts escapes.
- The tree ends **from its leaves up**: a process whose children have ended gets 3 s to finish by itself (a
  `PyInstaller` launcher removes its unpacked folder only then), for at most 15 s (`UNWIND`), then what is left is
  killed.

`acp::stopped()` waits for every agent being stopped; `acp::stop_all()` stops every agent left and refuses new ones,
which the host calls before it exits (`main.rs`). The same `Process` runs the host's
[dev servers](dev-servers.md), and `process::list_processes` with `process::tree` (Unix) and
`Acp::job_processes` (Windows) list a tree for [background work](work.md#background-work-left-running),
[never through `ps`](codync-agent/what-runs.md); the host's [versions](bot-workspaces.md#versions) also use
`list_processes` to see whether any git runs before removing an old `index.lock`.

## Events

`events.rs`: each `session/update` becomes an `Update { session, event }`. An `Event` is one fact in the agent's own
terms; defaults, filters and where it shows are the host's (`agent/bot/updates.rs`).

| `Event` | ACP update | Carries |
|---|---|---|
| `Text` | `agent_message_chunk` | reply text; `notice` when the adapter passed a notification on as text (pi-acp) |
| `Thought` | `agent_thought_chunk` | reasoning |
| `UserText` | `user_message_chunk` | the user's words, replayed with a session's history |
| `ToolStarted`, `ToolUpdated` | `tool_call`, `tool_call_update` | a `ToolCall`: title, kind, status, content (text, a file's before and after, a terminal), locations; only what was sent is `Some` |
| `Plan` | `plan` | the plan's entries |
| `Usage` | `usage_update` | tokens in the context, the window, Claude's rate-limit reading |
| `ModelCall` | none: Copilot's own `assistant.usage` notification (`acp/copilot.rs`), sent to a client whose `initialize` asks for it (`events_meta`) | the tokens one model call sent, what the prompt cache gave and took of them, and how long the provider keeps it where it said so |
| `Compaction` | `compaction_update` | under way, done or failed, with the summary or the reason where the agent says it |
| `ConfigOptions` | `config_option_update` | the options as sent, which `Modes::from_session` reads |
| `ModeChanged` | `current_mode_update` | the mode |
| `Commands` | `available_commands_update` | the `/` commands offered |
| `Task` | `async_task_*` (Codync's adapters), or `acp/own_turns.rs` | background work that began, moved on or ended: a command, a workflow, a subagent, a monitor, [a turn of the agent's own](chat-messages/own-turns.md) |
| `HookFailed` | `hook_failed` (Codync's Claude Code adapter, when the session asks for `include-hook-events`) | a hook that failed, not one that refused a call (exit 2): the event it ran on, its exit code, the start of its stderr |
| `Other` | anything else | the update as sent |

`Event::Other` is why a newer adapter never breaks reading: an unknown kind is still delivered. Claude's adapter adds
two things to a tool call (`events/claude.rs`): `parent`, the `Agent` call whose subagent made it, and `subagent`,
what a subagent's launch reports (its type, model, and once done its tokens, tool calls and time). Devin's
(`events/devin.rs`) names the subagent on each call it makes, `made_by`, and such a call never gets an end of its own.
The subagent's start (its type, model and whether it runs in the background) and its end (`ended`) come as a `subagent`
in an update of the subagent's own id, which no call has ([Devin CLI](../upstream-agents/devin.md)).

## Signing in

Three sources say whether an agent is signed in, and the crate reads all three.

- **Its CLI** (`backends/sign_in.rs`): for the six agents with a check, `cli_signed_in` runs it (15 s at most) with
  the environment the agent itself gets, so both judge the same login. `refresh_sign_in` re-checks every installed
  one; `signed_in(id)` is the last answer, `None` when it can't tell.
- **A refused prompt wins** (`note_prompt_refused` / `apply_prompt_refusal`): `claude auth status` still says signed
  in after a token was revoked, and WorkBuddy opens a session with no token. A prompt refused for auth marks that
  login signed out until a prompt succeeds, a sign-in finishes, its check says signed out once, or the saved login
  changed since (`login_stamp.rs`): [what it watches, and its limits](marketplace/stopped-login.md).
- **ACP** (`acp/auth.rs`): `methods` reads the `authMethods` an agent advertises into three kinds: `Terminal` (a
  command for a setup terminal, never sent to clients), `Agent` (it signs itself in on `authenticate`, usually a
  browser on the computer) and `EnvVar` (keys the user types, set in its environment on every launch). It leaves out
  a terminal method that names another harness's CLI (Kilo's names `opencode`), a method that needs a UI the app
  doesn't have, and a key listed twice. `reported_login` reads the agent's first `_auth/status_update`.

`backends::login_command(id)` is the catalog's own sign-in command with the CLI resolved; an npm agent whose
registry build is its CLI can sign in without the CLI installed. Antigravity and WorkBuddy have none: only their
ACP server's own methods sign in the session Codync runs. WorkBuddy also needs its saved session moved aside before
a sign-in (`move_saved_session_aside`), and says who is signed in only through `_codebuddy.ai/getUserInfo`
(`acp::codebuddy::signed_in`, which reads nothing else of that answer: it carries tokens). What the apps do with all
this: [a login that stops working](marketplace/stopped-login.md).

## Models, reasoning and Fast mode

- **Models** (`acp/models.rs`): `catalog` builds an agent's model list from a `session/new` answer (its
  `configOptions`, or the older `models` field), with each model's reasoning settings. Settings that depend on the
  model are read by switching a session **made for this alone** to each model in turn, never a session that does
  work, for 30 s at most: models not reached are listed without settings (`settingsUnread`). Cursor lists them only through its own `cursor/list_available_models`, and names a variant
  `model[effort=high,fast=true]` (`cursor_variant`). `check_options` refuses a setting the model doesn't list. In
  the apps: [model selection](marketplace.md#model-selection).
- **Fast mode** (`config.rs`): Claude’s `fast` or an adapter’s `fast-mode` session option, a boolean or an on/off
  select. `fast_mode_refusal` reads why the agent turned it off by itself, which Claude's adapter puts only in the
  option's description; `FastModeSupport` is what a bot's agent says about it. In the apps:
  [Fast mode](marketplace.md#fast-mode).

## Modes

`modes.rs`: how an agent asks before it acts (Claude's Manual / Accept edits / Plan / Auto, Codex's Read-only /
Default / Auto review / Full access), read from its `mode` config option or the older `modes` field.

- **Auto** (`modes::AUTO`) is Codync's one name for "the agent decides what is safe and asks about the rest":
  Claude's `auto`, or a mode named "Auto review" (Codex's `agent`). Only those two: another agent's `auto` may
  approve everything (goose's).
- **`switch(modes, wanted)`** says what a session does for the mode a bot wants: nothing, change to a mode, or
  `Missing`. A missing mode means the turn doesn't start (`FailureKind::ModeMissing`), rather than run in one the
  user didn't pick. A bot that wants Auto on an agent without one keeps the agent's own.
- **`ASK` and `APPROVE`** (`"ask"`, `"approveAll"`; not `approve`, which is Goose's mode that asks before every tool)
  are Codync's two choices, listed for an agent that lists no modes: what is done with what it asks (a card, or approve
  it). On any agent `switch` keeps the mode its session opened in for them (`Stay`, or back to it), as for no mode, so
  they carry over to every agent (`carries_over`, with `AUTO`): a bot moved to Claude in `approveAll` works in its
  default mode with every request approved, never in a stand-in. An agent with a mode by that id (Kimi's `ask`) runs it.
- **Ranking**: a mode's id or name places it from read-only and plan (0), ask, manual, default and dontAsk (1),
  auto-edit and acceptEdits (2), Auto (3) to bypass, full access, YOLO and `approveAll` (4). Words it doesn't know
  rank as the most permissive, so they never stand in for another. `asks_nothing(mode)` is rank 4: the host lets
  Codync's own actions run without a card only then. Two things use it: `stand_in` picks the mode a [fallback](agent-fallback.md) step runs in when it lacks
  the bot's (the freest that is no freer), and `under(wanted, Ceiling)` the mode a turn runs in under a
  [network ceiling](codync-network.md#ceilings-auto-and-ask) (`Ask` or `Auto`) or a plan thread (`ReadOnly`: only a
  read-only or plan mode, `read_only(mode)`), never freer than the bot is set.
- `switch` gives a session the bot's mode: its own id, or its stand-in (`Modes::stand_in`, the freest of its modes no freer than the bot's, same rank included) on an agent without it. `models_chain::Family` names Claude Code's model families and the order they stand in for one whose own limit is used up (Fable → Opus → Sonnet), and which usage windows are one model's own (`is_scoped`).

In the apps: [agent modes](marketplace.md#agent-modes).

## MCP servers

Two agents lose servers an app asks for, and the crate gets them through.

- **A clashing name** (`mcp_names.rs`): a requested server whose name Codex's own `config.toml` already uses (a
  disabled entry too) would merge into the user's entry, since Codync's adapter hands servers over as overrides, and pi does the same for its `mcp.json`. `avoid_clashes` reads
  those files (Codex: the user's, `/etc/codex` on unix, and `.codex/config.toml` in the working folder and each one
  above it; pi: its agent folder and `<cwd>/.pi`; for both, the folder a login profile moved them to) and renames a clashing server `<prefix>-<name>`, then `-2`…; `name_of` says what the agent calls a
  server in its tool calls. Names that differ only in `-` and `_` count as one, as they do for pi.
- **pi** (`pi.rs`): pi-acp takes a session's `mcpServers` and never hands them to pi. `pi::env` points
  `PI_ACP_PI_COMMAND` at a launcher that starts pi with an extension of the app's, which registers the servers it
  finds in `<APP>_PI_MCP_SERVERS` (pi 0.99 or later) with the tool-call timeout the app passes (pi's own is 60 s).
  The same extension reports the error pi ended a turn in, which pi-acp drops (it answers `end_turn`):
  `turn_error_text` and `turn_result` turn it back into a failed turn, `billing_error` for a 402, `rate_limit` for a
  429, `overloaded` for a 5xx.
- **A project's own config** (`project_config.rs`, `project_mcp.rs`, `project_hooks.rs`), for an app that starts the agent outside the
  project: `project_config::find` lists the files and folder entries each agent reads from the folder it starts in
  (`CLAUDE.md`, `.claude/skills/*`, `AGENTS.md`, `.codex/config.toml`…), with where a second copy layers under the
  folder's own, which file stands in for another (`stands_in_for`: Claude Code reads `AGENTS.md` only where there is
  no `CLAUDE.md`; `item_at` looks an item up by path; `sets_up_model`: OpenCode's files there are why one started elsewhere lacks a model) and which need Codex's trust. Each item has a `Category` (instructions, settings, mcp, skills, agents,
  commands, rules; serialized lowercase) and `Found::name()` gives an entry's name within it (`review` for
  `.claude/skills/review`), for an app that groups them; `project_mcp::parse` reads Claude Code's `.mcp.json` (local and remote
  servers), `expand` fills in its `${VAR}` / `${VAR:-default}` as Claude Code does, and `disabled` gives the servers
  the user turned off (`disabledMcpjsonServers`). `project_hooks::in_project` gives a Claude Code settings file with
  each command hook run in the project, since Claude Code runs hooks where the session started (`Item::hooks` marks the
  files that can hold them); `hooks` and `with_hooks` read and replace that section alone. Codync's use:
  [project agent settings](project-agent-settings.md).
- **An agent's skill files** (`skill_files.rs`): `skill_files::find(agent, project, home, name)` gives the
  `SKILL.md` of a skill the agent lists as a `/` command, from the folders that agent reads and in its own order
  (Claude Code: `~/.claude/skills` before the project's, never `.agents/skills`; others: the project's first, with
  the Agent Skills `.agents/skills` after the agent's own folder, such as DeepSeek Harness's `.dsh/skills`), for a plain
  name only; a plugin's or bundled skill isn't found. Codync's use:
  [commands](marketplace.md#commands).

## The agent's own memory

`own_memory.rs`: an app that gives its bots one memory wants the harness's own off. `switch(id)` says where it can
be:

| Where | Agents | How |
|---|---|---|
| Any launch | Claude Code, Copilot, CodeBuddy, WorkBuddy | variables (`turn_off`), Copilot's `--excluded-tools`, Claude's session settings (`claude_settings_off`) |
| A folder the app owns | Qwen Code | settings it reads from its working folder (`set_in_folder`), never the user's project |
| Never | every other | |

`shared(id)` names the two that keep **one memory for all their sessions that can't be turned off** (Gemini CLI's
`~/.gemini/GEMINI.md`, Hermes Agent's `~/.hermes/memories`). Whether a bot keeps its harness's memory on is the
host's (`agent/own_memory.rs`; [context and memory](context-and-memory.md#memory-hostsrcchatmemory-crate-hostcratesmemory)).

## The agent's own MCP servers

`own_servers.rs`: an app can ask the agent to skip its own servers for one launch where supported:
the ones in its config files, its plugins' and its account's connectors, by the harness's own switch for one run.
`configured(id, env, cwd)` reads the servers in its config files where they go by name, and `turn_off` applies the
switch:

| Agent | How | What stays |
|---|---|---|
| Claude Code | `--strict-mcp-config` through the session's options (`claude_options_off`) | built-in tools such as Claude Artifacts may remain |
| Codex | `features.apps`, `features.plugins` and each configured server, in `CODEX_CONFIG`, with a stand-in for its command or address: `configured` also finds servers in files Codex may not load, and Codex [won't start](../upstream-agents/codex.md) on an override for one of those that has neither | none |
| OpenCode, Kilo | each configured server, in the inline config | one OpenCode gets from an organization's remote or managed config |
| Copilot | `--disable-builtin-mcps`, `--disable-mcp-server` for each | a plugin's |
| Grok, Mistral Vibe | variables | the ones in their own `config.toml` |
| oh-my-pi | nothing to do: over ACP it starts none of its own | the ones its own `mcp.acpServers` names |
| Cursor, Antigravity, Hermes Agent, pi | no switch that keeps the app's | all |

Checked on the real CLI (macOS, December 2026) by the servers each session lists: Claude Code 2.1.354, Codex 0.167.0
(its latest version again in every run of the [upstream check](../guides/test-stack/upstream-agents.md), `test-host`) and
Copilot 1.0.129. OpenCode 1.19.5 and Kilo 7.8.40 list each server as disabled (`mcp list`) with the inline config a
launch gets; no session was started on them. The other rows rest on each agent's documentation, Grok's and Mistral
Vibe's launches checked on scripted stand-ins. The agents not in the table weren't looked at. Codync uses these switches for
[a bot that opts out](marketplace/agent-mcp.md) and [a test's host](../guides/test-stack/real-agents.md#what-a-real-agent-on-a-test-host-reaches) (`agent/own_servers.rs` in the host).

## Accounts

`accounts.rs`: more than one login to the same agent, so two bots run on two accounts at once. An account is a
folder (its **slot**) the agent keeps its login in, pointed at by the agent's own variables. The crate never reads a
token to use it, never stores one and never asks a provider who an account is; the agent's own CLI signs in and out.

Seven agents can have accounts (`accounts/agents.rs`): Claude Code, Codex, OpenCode, Devin, Google Antigravity, Pi
and Gemini CLI. For each, `Agent` says which variables point at the slot, which keys must be cleared so they don't
choose another login, how it signs in (its CLI in a terminal, or ACP `authenticate`), how to tell it is signed in
(the CLI's check, or the login's own files) and where its files say who it is (`identity`, never a provider call).
An OpenCode account signs in on [a server of its own](login-profiles/opencode.md) (`Agent::sign_in_flag`, `end_service`).

`Agent::share` runs before each start and gives the slot the user's own setup, everything but the login: folders
are linked (a junction on Windows, which needs no privilege) and files an agent rewrites by rename are copied.
Claude Code's global `CLAUDE.md` is linked and listed in the slot's `claudeMdExcludes`, so it loads once, as the
user's: a bot folder under the user's home would otherwise find `~/.claude/CLAUDE.md` again as a project's.
`shares_sessions` says whether a session one login opened can be reopened on another: false for OpenCode and Devin,
whose slot keeps its own sessions. The host uses it when the user switches a bot's or a
[thread's](work.md#a-threads-model) agent or login ([carrying the turn over](agent-fallback.md#carrying-the-turn-over),
`agent/bot/fallback/handoff.rs`): a session is kept for another login only where the two share it.

The variables per agent, what is shared, the API-key kind of profile and what the apps show:
[login profiles](login-profiles.md).

## Plan usage

`usage.rs` (the `usage` feature): how much of its plan each agent has used, as `Window`s (a share used and when it
resets, or a text note such as a balance). **No reading starts a model turn.** Sixteen agents have a reader, each a
module with its own `collect`:

| How it reads | Agents |
|---|---|
| Files on this computer | OpenCode (its database), Mistral Vibe (its session logs), Junie (the JetBrains quota file) |
| The agent's own CLI | Claude Code, Amp, Auggie, Hermes, Kilo, Kiro, oh-my-pi, Kimi Code (its screen, in a terminal) |
| The agent's own server, which asks its provider with its own login | Codex (`codex app-server`), Copilot (its headless server), Grok Build (its ACP billing extension), Antigravity (its ACP `/usage` command, or the running app's language server) |
| The provider's service | Cursor only: the one reader that sends a login anywhere, never logged |

- Claude has two more sources (`usage/claude.rs`): the status-line JSON (`statusline`) and the adapter's
  rate-limit event (`rate_limit`), the only reading for a `claude setup-token` login.
- A reader returns `None` when it has no reading this time (not installed, signed out). The ones that start the
  agent's ACP server take the app as `usage::App` (it starts the agent its way and keeps the one session an agent's
  readings share, as each new session leaves a conversation behind) and tell where a failing check stopped
  (`Stage`: `Start`, `Session`, `NoCommand`, `SignedOut`, `Prompt`, `Timeout`, `Parse`), so a changed report format
  shows as `Parse`. `Stage::skipped` marks `NoCommand` and `SignedOut` (the agent's sign-in error: signed out, or on
  an API key with no plan) as expected stops with nothing to read, which the host reports as skipped, not failed.
- A slash command is sent only once the session advertised it (`usage/acp_read.rs`): sent to an agent that doesn't
  know it, it would reach the model and spend the plan it was meant to read.
- One reading of an agent at a time (`usage::busy`).

Which agents are read, how often and what the apps show: [usage limits](usage-limits.md).

## Codex's own API

`codex_app.rs`: `codex app-server` (JSON-RPC on stdio, through the same `Acp`), for what an app asks Codex itself
without a model turn. `session` starts it, does the handshake, runs the work and stops the process, all under one
timeout. Two uses: the account's plan windows (`usage/codex.rs`) and `move_to_section`, which files a session in a
named section of Codex's own apps (made when there is none; `false` from a Codex older than sections), used by
`agent/bot/codex_section.rs`. A new session or fork joins **Codync** on its first streamed text, thought or tool
call (or turn completion, retrying transient errors; [Codex](../upstream-agents/codex.md)). A resumed session stays where the user put it.

## Surviving a host restart

`shim.rs`, `shim/serve.rs`, `acp/shimmed.rs` (macOS and Linux): a small process of its own holds the agent's stdio
on a Unix socket, numbers each line it writes and keeps what the app hasn't confirmed. `Acp::spawn_shimmed` starts
an agent under one, `Acp::detach` leaves it running and `Acp::attach` reaches it again from the next process, with
the lines it missed and the requests no one answered. **Only `Detach` leaves the agent running**: a connection that
ends any other way stops it, and a detached shim stops its agent after 10 minutes without an app (`UNATTENDED`).
Without a working shim the agent starts as `spawn` starts it.

The protocol, what the host leaves running and how the next host takes a turn over:
[agents that outlive a host restart](../architecture/agent-shim.md).

## Platform differences

| | macOS | Linux | Windows |
|---|---|---|---|
| Command lines | `sh -c` | `sh -c` | `cmd /c`, the line in a variable |
| Process tree | its own session | its own session | job object, started suspended |
| Shim | yes | yes; under systemd in a scope of its own | none: agents end with the app (`acp/unshimmed.rs`) |
| System proxy passed on | yes | no (programs read only the environment) | yes; not a setup script (`AutoConfigURL`) |
| Login `PATH` | login shell | login shell | registry |
| Account folders | symlinks | symlinks | junctions; a file is copied once |
| WorkBuddy | yes | not offered | yes |
| Doubao | Apple silicon only | x64 only | x64 only |
| Install scripts | all | all | not OpenCode's, goose's or Mistral Vibe's |

## Known limits

- **Readers and accounts written from source, never run signed in**: the usage readers for Auggie, Kilo and Grok
  Build, and Gemini CLI's accounts, were written from the agent's source or binary; no signed-in computer has run
  them yet (each says so in its file).
- **One install of a kind at a time**: a large archive download holds up another archive agent's first start, and a
  long npm install another npm agent's (`registry.rs`).
- **Codex profiles' MCP servers aren't read**: a server under `[profiles.<name>.mcp_servers]` that clashes isn't
  renamed (`mcp_names.rs`), nor is one there turned off with [Codex's own](#the-agents-own-mcp-servers).
- **Registry-only agents** have no install command, sign-in command, sign-in check, accounts or usage reader: Codync
  installs their build and the user signs in.
- **A package changed under the same version** (the registry's entry names another package, its version unchanged) is
  installed again into the same folder, which an agent started from it may still be running from.
- **Own memory** can be turned off for five agents only; Gemini CLI and Hermes Agent share one that can't be.
- **Own MCP servers** all stay on in Cursor, Antigravity, Hermes Agent and pi, and some in Copilot, Grok and Mistral
  Vibe. Where they go by name (Codex, Copilot, OpenCode, Kilo), one set in a file `own_servers::configured` doesn't
  read stays on.
- **A Python agent and a CIDR bypass**: a system bypass entry that is a range is passed on in `no_proxy`, which
  Python matches by name only, so such an agent sends that address to the proxy.
- **No shim on Windows**: a restart there resumes the turn the old way.

## Code and verification

- `host/crates/agent/src/`: one module per part above; the full list with its files is in
  [file structure](../architecture/file-structure.md).
- In the host: `agent/mod.rs` (`init_runtime`), `agent/bot/launch.rs` (candidates, the handshake, shims),
  `agent/bot/updates.rs` (events), `agent/bot/modes.rs`, `agent/bot/session.rs` (MCP names, pi),
  `agent/bot/adopt.rs` (attach), `agent/auth.rs` and `agent/auth/` (sign-in, models), `agent/login_profiles/`
  (accounts), `agent/own_memory.rs`, `agent/own_servers.rs`, `usage/` (which agents are read; `usage/reading.rs` is its
  `usage::App`).
- `cargo test -p codync-agent --features usage` in `host/` runs the crate's tests against fake agents
  (`tests/fixtures/`: Python scripts that answer as an agent, and captures of an ACP agent reporting its
  background work; `src/native/fixtures/`: lines Claude Code and Codex wrote in their own protocols). No test compiles the README's examples: check them by hand after changing one (`rustdoc
  --edition 2024 --test crates/agent/README.md` with `-L dependency=target/debug/deps` and an `--extern` for the
  crate and each crate an example uses).
  `tests/stop_all.rs` is its own binary, as `stop_all` closes the process-wide list for good.
- The real agents are checked by the `agent-upstream` workflow, daily, on agent-code PRs and on every release branch ([test stack](../guides/test-stack/upstream-agents.md)),
  and each one's bugs are on its page under [upstream agent bugs](../upstream-agents/README.md).
