# How Codex, Gemini CLI and Antigravity sandbox their agents

**Status: research** (2026-12-17), for the Bot Sandbox of the [Codync sandbox](codync-sandbox.md) plan (3a, 3b).
Nothing here is built; the decisions it feeds are in [the plan](codync-sandbox.md#open-decisions).

Sources, and how far each was checked:

| Agent | Read | Run |
| --- | --- | --- |
| Codex | `openai/codex` main `93fa3c4` (2026-12-16), source only; the three commits Codync's port came from, for the diff in [what Codync ports](#what-codync-ports-from-codex). Its sandboxing and approvals pages only as summaries: where they disagree with the code, the code wins | Never: Codex isn't installed on the computer the study ran on, so every Codex behavior below is read from the code |
| Gemini CLI | `google-gemini/gemini-cli` main `35d7eb3` (2026-12-16): `packages/cli/src/utils/sandbox.ts`, the `sandbox-macos-*.sb` profiles, `sandboxUtils.ts`, `config/sandboxConfig.ts`, `docs/cli/sandbox.md`, `docs/examples/proxy-script.md` | Never |
| Antigravity (`agy`) | Its official pages (sandbox, sandbox for the CLI, permissions), `agy changelog`, strings in the `agy` 1.5.31 binary (a single Go executable with no source: weaker than reading code) | `agy --help`, `agy acp --help`, `agy -p "/config"` (read only: no settings changed, no model run) |

Labels below: **code** (read in the source), **docs** (the agent's own documentation), **strings** (found in a
binary), **tested** (run on the Mac mini), **inferred** (follows from the above, not run), **unverified** (needs a
spike).

## The one difference that decides the design

There are two ways to sandbox a coding agent, and the three agents split between them:

| | Sandbox each command | Sandbox the whole agent |
| --- | --- | --- |
| Who | Codex; Antigravity's terminal sandbox; Gemini CLI's newer tool sandbox (`security.toolSandboxing`) | Codync; Gemini CLI's classic sandbox |
| What's inside | One shell command (Codex: also `apply_patch`), sandboxed again each time | The agent's whole process tree for its whole life: its CLI, its shell, its stdio MCP servers, its edit tools, its model traffic |
| What stays outside | The agent itself: its model traffic, approvals, MCP servers, web search | Only the program that started it (the Codync host) |
| Network off | Cheap: the command loses the network, the agent keeps its model | Cuts the agent from its own model, so there is no real "off": only a proxy that lets the model's domains through |
| Running once outside the sandbox | Cheap: the next command runs unsandboxed after the user approves | Expensive: the rules are fixed when the tree starts (Seatbelt, bubblewrap and MXC can't loosen a running process), so the agent must restart |
| Covers the agent's own edit tools and MCP servers | Only where the agent routes them through the sandbox | Always, the same for every agent |

Codync can't sandbox per command: the agent runs its own tools, and Codync never sees a command before it runs. It
can only start the whole agent inside the sandbox. That is why the Bot Sandbox's network setting needs a proxy
([3b](codync-sandbox.md#3b-network-allowlist)), and why "run once outside" stays out ([decided
6](codync-sandbox.md#decided)).

## Codex

### Settings (code)

Codex has two ways to write them: the older `sandbox_mode` (still read, translated into the new one) and permission
profiles. Against older docs: `--full-auto` is gone (now `--approve-for-me`), `/approvals` is now `/permissions`,
`approval_policy = "untrusted"` in a config file is an error, and `on-failure` is an alias of `on-request`.

| Mode | Files | Network | In `/permissions` |
| --- | --- | --- | --- |
| `read-only` (`:read-only`) | read everything, write nothing | off | Read Only |
| `workspace-write` (`:workspace`) | the project, `/tmp`, `$TMPDIR` and `writable_roots`; inside them `.git`, `.agents`, `.codex` and `.aws` read only | off unless `network_access = true` | Ask for approval (formerly Default), Approve for me (same sandbox; an AI reviewer decides when to ask) |
| `danger-full-access` | no sandbox | open | Full Access, approval policy `never` |

- `[sandbox_workspace_write]` has four keys: `writable_roots`, `network_access`, `exclude_tmpdir_env_var`,
  `exclude_slash_tmp`. Permission profiles (`[permissions.<name>]`, chosen by `default_permissions`) extend a built-in
  one with per-path `read`/`write`/`deny` (deny beats write beats read) and a `network` table.
- CLI: `--sandbox`/`-s`, `--add-dir`, `--approve-for-me`, `--dangerously-bypass-approvals-and-sandbox` (`--yolo`),
  `-a on-request|never`.
- Project trust: an undecided folder opens Read Only; an untrusted one asks for every command and doesn't load the
  project's `.codex/config.toml`, hooks or rules. Organizations can limit the modes (`requirements.toml`).
- **The sandbox is the guarantee, asking is the experience**: with `on-request` and the workspace sandbox, an ordinary
  command no rule matches runs in the sandbox without asking ("do not prompt for non-escalated, non-dangerous
  commands; let the sandbox enforce restrictions", `exec_policy.rs`). Codync's [decided 1](codync-sandbox.md#decided)
  is the same idea.

### Network: a switch and a proxy (code, docs)

The network itself has two states, Restricted (default) or Enabled. Domain filtering is a separate, experimental
piece that is off by default: the managed network proxy (`codex-rs/network-proxy`, feature `network_proxy`), which
only narrows a network that is already on.

When it runs, Codex sets a dozen proxy variables for the command (`HTTP_PROXY`, `HTTPS_PROXY`,
`ALL_PROXY=socks5h://…`, `npm_config_proxy`, `NODE_USE_ENV_PROXY=1`…), and the sandbox may connect only to the proxy's
localhost ports. The proxy, outside the sandbox, checks the deny list, then private addresses, then the review list,
then the allow list: allowed passes, denied or private gets a 403 at once, anything else holds the connection and asks.
A program that ignores proxy variables has no network (fail closed). On Linux only, a "transparent TCP" mode adds a
fake interface and DNS (one `198.18.x.x` address per domain) so every TCP connection reaches the proxy anyway.

- Domains: `example.com` (only it), `*.example.com` (only subdomains), `**.example.com` (both), `*` (allow only); deny
  always wins.
- `allow_local_binding` is off by default: `localhost` and private ranges are refused unless allowed, also when an
  allowed domain resolves to one (DNS rebinding).
- `mode = "limited"` allows only GET and HEAD (blocks uploads; needs TLS interception).
- A block asks in the terminal: just this once / for this conversation / in the future (written to
  `~/.codex/rules/default.rules`, effective at once) / no. It doesn't ask when the approval policy is `never` or an
  administrator allows only managed domains: the command gets HTTP 403 (`x-proxy-error: blocked-by-allowlist`) and
  the model is told the domain isn't on the allowlist.

How each backend lets the sandbox reach only the proxy:

| Backend | Network off | Only the proxy |
| --- | --- | --- |
| macOS Seatbelt | no network rules (deny default) | `(allow network-outbound (remote ip "localhost:<port>"))`, one rule per proxy port |
| Linux bubblewrap | seccomp refuses sockets (Codync ports this filter) | `--unshare-net`: a namespace with no interface; a localhost listener inside is joined by a socketpair to the real proxy outside (`proxy_routing.rs`); transparent TCP optional |
| Linux Landlock | Codex no longer uses Landlock for files; managed network always goes through bubblewrap ("filesystem-restricted execution requires bubblewrap to isolate app-server sockets") | refused |
| Windows MXC | egress, ingress and host loopback denied | egress only to `127.0.0.1`/`::1`, which needs `allow_local_binding = true` (MXC's loopback rule covers both directions) |
| Windows elevated | a dedicated offline local account, firewall and WFP | same account, firewall open only to the proxy port |

### Leaving the sandbox (code)

A command that fails in the sandbox (`git commit`: `.git` is read only) reports the failure to the model; nothing
asks by itself. The model may run it again with `sandbox_permissions: "require_escalated"`, a justification (the
question the user sees) and an optional `prefix_rule` (`["git","commit"]`). Approved, the command runs with no sandbox
at all; "don't ask again for commands that start with …" writes a rule. Experimental gentler forms keep the sandbox
and widen it for one command (`with_additional_permissions`) or for the turn or conversation (the
`request_permissions` tool). A blocked command is recognized by text in its output (`operation not permitted`,
`read-only file system`) and, on Linux, `SIGSYS`; Seatbelt's log isn't read.

### Locked paths (code)

In writable roots only four names are read only: `.git`, `.agents`, `.codex`, `.aws` ("AWS profiles can select
credential helpers that the application executes"), also when they don't exist yet on macOS (a regex rule) and Linux
(an empty read-only folder mounted in their place); on Windows only existing ones. Since the whole `.git` is read only,
`git commit` fails in Codex's sandbox and asks to leave it. When `.git` is a file (a worktree), its `gitdir:` target is
locked too, not its `commondir`. Credentials such as `~/.ssh` stay readable on macOS and Linux, and environment
filtering is off by default (`*_TOKEN` reaches the command).

Codync's [lock list](codync-sandbox.md#decided) differs on purpose: it locks only `.git/hooks` and `.git/config`, not
all of `.git` (with no way out of the sandbox, a bot that couldn't commit couldn't finish its work), and it locks many
more names that something trusted runs later (hook managers, editor and agent settings, shell rc files), hides
credentials, and drops secret-looking variables.

### Limits Codex states in its code

- Aliases, hard links and moves made outside the sandbox afterwards, and inherited file descriptors, aren't covered by
  path rules (the same for Codync).
- Glob denies on Linux and Windows expand at start; files made later aren't denied (macOS uses a regex).
- A protected path behind a writable symlink refuses to start rather than run weaker (Codync too: fail closed).
- Windows: a missing `.git` or `.codex` isn't protected; the unelevated mode can't deny reads, and its network off is
  only environment variables.
- `CODEX_SANDBOX*` and `CODEX_PERMISSION_PROFILE` are informational; a child can change them, so they prove nothing.

### What Codync ports from Codex

| Codex | Codync |
| --- | --- |
| The three Seatbelt `.sbpl` files | Identical to Codex main |
| `seatbelt.rs`, `seccomp.rs`, `bwrap.rs` since the pinned commits | No new rules: refactors (a mount plan in `mounts.rs`), and the legacy Landlock file rules removed |
| Landlock for files | Codex main deleted it after `48056df`; Codync keeps it where bubblewrap can't run ([D3](codync-sandbox.md#open-decisions)) |
| MXC `policy.rs` since `6837a0f` | Codex now skips drives with no media or an unrecognized volume; Codync reads every removable drive's root. Whether MXC fails to start with an empty card reader is unverified |
| Managed proxy, the per-backend "only the proxy" rules, bubblewrap's bridge, the domain syntax | Part 3b's core, written anew: `codex-network-proxy` isn't on crates.io, pins `rama 0.3.0-alpha.4` and Codex's own crates, and carries TLS interception Codync doesn't need. The domain matcher can be ported (`domain_matcher.rs`, Apache-2.0, recorded in `UPSTREAM.md`) |
| Transparent TCP with a fake DNS | Not now: Linux only, a TUN device and a TCP stack; only if an agent turns out to ignore proxy variables |
| The whole `.git` read only | Different on purpose (above) |
| A bundled `bwrap` (checked by SHA-256) when none is installed | See [D3](codync-sandbox.md#open-decisions): it fixes a missing `bwrap`, not Ubuntu 24.04's AppArmor |
| Elevated and unelevated Windows sandboxes | Not taken: they need administrator rights; MXC is the direction |
| MCP servers and web search outside the sandbox, no environment filtering, credentials visible | Not taken: Codync holds the whole tree and is stricter |

## Gemini CLI

Gemini CLI sandboxes the **whole CLI**, like Codync, and hits the same problem: with the network off it can't reach
its own model. Its answer is the one [D1](codync-sandbox.md#open-decisions) proposes: the sandbox may connect only to
one localhost proxy, and the model's domain is one more allowlist entry. But Gemini only makes the opening; the proxy,
its list and any notice of a block are the user's to write.

It has two sandboxes:

| | The whole CLI (classic) | Tools only (`security.toolSandboxing`) |
| --- | --- | --- |
| Holds | The `gemini` process and every child | Each shell command and file write, like Codex |
| Turned on by | `-s`, `GEMINI_SANDBOX=true\|sandbox-exec\|docker\|podman\|runsc\|lxc`, settings `tools.sandbox` | settings `security.toolSandboxing: true` (restart) |
| Default | off | off |
| Network | all, or only `localhost:8877` (the proxy) | on or off; no domains |
| On a block | the program's own error; nothing on screen | a "Sandbox Expansion Request" dialog (more folders or network for this once); `npm install`, `git`, `curl` ask beforehand |

### How it enters the sandbox on macOS (code)

1. Outside: it reads settings, signs in or refreshes its Google token first (its code says the sandbox breaks the
   OAuth browser redirect), asks about folder trust, and refuses to sandbox in the home folder or `~/.gemini`.
2. With `GEMINI_SANDBOX_PROXY_COMMAND` set, it runs that command outside, waits until `localhost:8877` answers, and
   sets `HTTPS_PROXY=http://localhost:8877` for the sandbox.
3. It runs itself again: `sandbox-exec -f sandbox-macos-<profile>.sb … gemini …`; inside, `SANDBOX` stops it from
   re-entering. Its state moves to `~/.cache/.gemini` (`~/.gemini` is read only inside). How the token is read inside
   under the strictest profiles wasn't found (unverified).
4. Its model client follows `HTTPS_PROXY` (`setGlobalProxy`), so model traffic goes through the proxy too.
5. If the proxy dies, Gemini kills the sandboxed CLI (fail closed).

Container mode (Docker, Podman, gVisor): settings go in cleaned of hooks and commands, `~/.config/gcloud` read only,
the API key by environment. `networkAccess: false` is an internal network with no way out, the Gemini API included
(its docs say so); with a proxy command, the proxy runs in a second container joined to both networks as the only way
out.

### Seatbelt profiles (code)

Two axes: how much it reads and writes (`permissive`, `restrictive`, `strict`) × the network (`open`, or `proxied`:
only `localhost:8877`). Chosen by `SEATBELT_PROFILE`, default `permissive-open`; custom ones in
`~/.gemini/sandbox-macos-<name>.sb`.

| Profile | Reads | Writes | Network |
| --- | --- | --- | --- |
| `permissive-open` (default) | everything | the project, temp, caches, `~/.npm`, `~/.cache`, up to five added folders | open; any port may listen |
| `permissive-proxied` | everything | same | only `localhost:8877` out; inbound only to 9229 (the debugger) |
| `restrictive-open` / `-proxied` | everything | same | open / proxy only; inbound 9229; only the `sysmond` Mach service |
| `strict-open` / `-proxied` | only the project, system folders and a few tool folders (`~/.npm`, `~/.nvm`, `~/.config`, `~/.gitconfig`); elsewhere only `stat` | same | as `restrictive` |

Every profile: `~/.gemini` read only; its credential, token, trust and policy files unreadable wherever they are (by
file name); every `.env` and `.env.*` unreadable; container daemons' sockets, binaries, Mach services and shared
memory blocked. Codync covers the same daemons by allowing Unix sockets only inside writable roots and hiding the
daemons' sockets; Gemini's extra block on the `com.docker.*` Mach services is worth a look with the rest of the Mach
rules.

Gemini's own documentation says: the sandbox lowers the risk, not all of it; GUI programs may not start inside; a
profile is fixed at start (a change restarts, as in Codync); containers lack `npm`/`npx` by default, so `npx` MCP
servers break; gVisor and `networkAccess: false` can't reach the Gemini API; gVisor can't see the computer's
`localhost`.

Settings and screen: the switch is `-s`, then `GEMINI_SANDBOX`, then settings (`-s` overrides the variable with
`true`); profiles and the proxy only by environment variables, so the proxied mode is a developer's tool. The status
bar shows `no sandbox` (red), `current process`, `all tools` or `untrusted`.

## Antigravity

Antigravity (`agy`) sandboxes **each command**, like Codex: its "terminal sandbox" "isolates agent shell commands
inside OS-level container boundaries" (docs). `agy` itself, with its model traffic, MCP, browser sub-agent and
approvals, stays outside, so a sandbox without network doesn't cut its model. Google's two generations take opposite
paths: Gemini CLI the whole CLI, Antigravity each command.

| | Terminal sandbox | Source |
| --- | --- | --- |
| macOS | Seatbelt (`/usr/bin/sandbox-exec`), with `(allow network-outbound (remote tcp "localhost:%s"))` and a list of allowed loopback ports | docs; strings |
| Linux | kernel namespaces (files, processes, network). Where AppArmor refuses unprivileged user namespaces (Ubuntu 24.04's default), the sandbox option and Auto mode disappear and every command asks. Not said whether it is bubblewrap; no `bwrap` in the strings | docs, changelog |
| Windows | AppContainer, Windows 11 24H2 with the August 2026 update (the same floor as Codync's MXC); older Windows asks for every command | docs |
| Default | The app's default preset (Request Review) turns it on where available. The CLI: `enableTerminalSandbox` false, but `agentMode` defaults to `auto`, which always turns it on. `agy -p "/config"` showed `agentMode auto`, `enableTerminalSandbox false`, `toolPermission request-review`, `sandboxProxy` empty | docs; tested |
| Turned on by | `--sandbox` (on `agy` and `agy acp`), `enableTerminalSandbox: true`, `--mode auto`, `toolPermission: "proceed-in-sandbox"` | tested (`--help`); docs |

A separate "computer" sub-agent runs commands under a stricter Seatbelt of its own (no `open`, no `osascript`)
(strings).

**Network.** Sandboxed commands have no network by default (docs). Domains approved for `read_url` form the
sandbox's outbound allowlist: host name and subdomains, not paths ("Domains allowed under read_url are added to the
sandbox's outbound allowlist", docs), so reading a page and a command's network share one list. The proxy runs in
`agy`, outside the sandbox (strings: `startLocalProxy`, `writeProxyCert`, `writeNetworkRules`); it intercepts TLS with
its own certificate (passed by `SSL_CERT_FILE`), so it can match paths. Plugins' tokens don't enter the sandbox: a
command gets a stand-in, which the proxy swaps for the real token only in the `Authorization` header (changelog).
Blocked connections are recorded even when the command succeeds; the agent then asks to run outside (the user
approves in Request Review, a reviewer agent in Auto) (docs, changelog). A `sandboxProxy` setting (with
`http.password`) routes the sandbox through the user's own proxy (tested: the field exists; what it enforces is
inferred). The model is reached by `agy` itself (`--cloud_code_endpoint`, default `https://daily-cloudcode-pa.googleapis.com`),
never through the terminal sandbox (inferred). The browser sub-agent follows `execute_url` and `download_url`
grants, not `read_url` (docs).

**Modes and the sandbox** (docs):

| Preset / CLI setting | Sandbox | Shell commands |
| --- | --- | --- |
| Request Review (default) / `request-review` | on where available | ask inside the sandbox too; leaving it always asks (unless a `command(...)` rule allows) |
| `proceed-in-sandbox` | on | run inside without asking; leaving asks |
| Auto / `--mode auto` | on | run inside without asking; leaving goes to a reviewer agent, which asks the user only when risky |
| Turbo / `always-proceed` / `--dangerously-skip-permissions` | off | all run; the administrator's and user's deny rules still apply |

Rules (`read_file`, `write_file`, `read_url`, `execute_url`, `download_url`, `command`, `mcp`) rank Deny > Ask >
Allow; `unsandboxed(...)` works only for business and enterprise accounts. Whether Strict forces the network off is
unverified. The sandbox hides by default (changelog, stricter with each release) `~/.config` (except common tools'
settings), `~/Library/Application Support`, `~/.docker`, `~/.kube`, `~/.git-credentials`, and keeps `.git` read only.
Since 1.5.x `agy acp` reads the permissions saved in its `settings.json`; Codync runs it with
`--app-data-dir antigravity-acp`, so it reads that folder's settings (inferred).

**Gemini CLI and Antigravity.** Google's post of 2026-05-19 ("Transitioning Gemini CLI to Antigravity CLI"): from
2026-06-18 Gemini CLI and the Gemini Code Assist IDE extensions stop serving Google AI Pro and Ultra, and the free
individual tier; Gemini Code Assist Standard and Enterprise, and paid API keys, keep Gemini CLI. Read as a summary.
Codync supports both ([Antigravity](../upstream-agents/antigravity.md), [Gemini CLI](../upstream-agents/gemini-cli.md)).

## Codex and Claude Code, for outside sources (2026-12-14)

An earlier comparison, made for [sandbox for outside sources](external-sandbox.md).

| | Codex | Claude Code |
|---|---|---|
| Switch | `sandbox_mode`: read-only, workspace-write, danger-full-access | `sandbox.enabled`, off by default |
| Writable | cwd, `/tmp`, `$TMPDIR`, `writable_roots` | cwd, `$TMPDIR`, `--add-dir`, `filesystem.allowWrite` |
| Locked inside writable roots | `.git`, `.codex`, `.agents`, `.aws` | `.claude`, `.mcp.json`, `.git/hooks`, `.git/config`, shell rc, editor settings |
| Reading | wide; permission profiles can deny paths | wide; hides `~/.ssh`, `~/.aws`, gcloud, `~/.gnupg`; `denyRead` |
| Network | off in workspace-write, a domain allow list through a proxy | a proxy with `allowedDomains` |
| Approvals | a separate `approval_policy` | the permission mode first, then the sandbox |
| Escape | the model asks to escalate; rules run some commands outside | `dangerouslyDisableSandbox`, or strict mode |
| Wraps | tool commands only | Bash only |
| Per OS | Seatbelt, bubblewrap + seccomp, Windows MXC | Seatbelt, bubblewrap, no native Windows |

Codync takes the writable list, locked paths inside it, sandbox and approvals as two separate axes, wide reading,
and the same mechanism per OS. Where it differs:

- **Network can't be off by default.** Codync wraps the whole agent, which must reach its model's API. A switch comes
  with a domain allow list proxy.
- **No escalation and no "run this once outside"** ([decided 6](codync-sandbox.md#decided)): more access means another
  writable folder.
- **Credentials hidden by default.**
- **A scope choice** (outside only, or everything), because what Codync mainly guards against is outside text.

## Side by side

| | Codex | Gemini CLI | Antigravity | Codync (proposed Bot Sandbox) |
| --- | --- | --- | --- | --- |
| Holds | each command | the whole CLI (or tools only) | each command | the whole agent tree |
| Model traffic inside | no | yes | no | yes |
| macOS | Seatbelt | Seatbelt or a container | Seatbelt | Seatbelt |
| Linux | bubblewrap | containers (bubblewrap for tools only) | namespaces (none where AppArmor refuses them) | bubblewrap, else Landlock ([D3](codync-sandbox.md#open-decisions)) |
| Windows | its own (MXC, elevated, unelevated) | Low integrity level | AppContainer | MXC |
| On by default | yes (workspace) | no | the app yes; the CLI by mode (its default Auto turns it on) | no ([decided 10](codync-sandbox.md#decided)) |
| Network by default | off | open (`proxied` optional) | off | open ([D1](codync-sandbox.md#open-decisions)) |
| Allowlist | experimental built-in proxy | the user writes the proxy | built-in proxy; list = `read_url` grants | built-in proxy in the host |
| Sandbox may connect to | the proxy's localhost ports | `localhost:8877` | the proxy's port and listed local ports | the bot's proxy port and the host's port ([D7](codync-sandbox.md#open-decisions)) |
| On a block | holds the connection and asks | a bare 403 | recorded; the agent asks to leave | 403, a chat notice and "Add to allowlist" ([D2](codync-sandbox.md#open-decisions)) |
| Needs more | run once outside | restart, or the Expansion dialog | run once outside (Auto: a reviewer agent) | add it in settings; later a `request_access` card ([D4](codync-sandbox.md#open-decisions)) |
| Status shown | `/permissions`, `/status` | status bar | | a sandbox mark in the chat header (proposed) |

## What Codync takes

| From | Practice | Verdict | Where |
| --- | --- | --- | --- |
| all three | Only one localhost port per proxy open to the sandbox; the model's domain is one list entry | Already [D1](codync-sandbox.md#open-decisions)/[D7](codync-sandbox.md#open-decisions); three upstreams show it works | 3b |
| Codex | Domain syntax, deny wins, private addresses need an explicit allow | Take (rewrite the matcher) | 3b |
| Antigravity | Host plus subdomains, no paths | Take | 3b |
| Gemini CLI | Proxy gone → stop the sandboxed agent | Take: a bot on an allowlist stops its turn with the reason, never runs on with rules and no proxy | 3b |
| Codync's own rule | The proxy listens on `127.0.0.1` only, one random port per bot (Seatbelt lets each bot reach only its own), plus per-bot proxy credentials where loopback is open to all (MXC) | Take; whether each agent's HTTP client sends proxy credentials is unverified | 3b |
| Antigravity | Record a blocked connection even when the command succeeds | Take: the D2 notice can't wait for a failure | 3b |
| Gemini CLI | A sandbox status in view | Take: a mark beside the bot's name or in the chat header, on every client | 3a |
| Gemini CLI | Refuse the home folder or an agent's settings folder as a sandbox root | Take: also refuse them as writable folders | 3a |
| Gemini CLI | Sign in outside first | Partly: Codync's agents run for hours and refresh tokens inside, so their sign-in files stay readable to them; a first sign-in (a browser redirect) happens outside | 3a |
| Antigravity | Hide common secret folders (`~/.config`, Application Support, `~/.docker`, `~/.kube`) | Consider: hide more, keeping what the agent's own tools need (`gh`'s settings) | 3a |
| Gemini CLI | Hide every `.env` | Consider later: an allowlist can't stop secrets going to a listed domain, so fewer readable secrets help, but many projects' tests read `.env`. Perhaps "hide `.env` in allowlist mode" | 3b |
| Antigravity | Stand-in tokens swapped in by the proxy | Later: keeps `gh` and git tokens out of the sandbox, but needs TLS interception (Codync's own CA) | after 3b |
| Gemini CLI | permissive/strict × open/proxied names | No: too abstract; Codync keeps one switch, writable folders and the network choice | |
| Codex, Gemini CLI, Antigravity | Run once outside, the Expansion dialog, a reviewer agent deciding | No: Codync can only widen settings and restart ([D4](codync-sandbox.md#open-decisions)), and never decides an agent's permissions for it ([decided 1](codync-sandbox.md#decided)) | |
