# Codync sandbox

**Status: in progress** (2026-12-14). Part 1 (the `codync-sandbox` crate) is built for macOS, Linux and Windows
(part 4's crate backend), and part 2 for plan threads and outside apps' threads on macOS, Linux and Windows; part 3 (the Bot profile, its
switch and its UI) is next, with its network allowlist and open decisions proposed from a study of how Codex, Gemini
CLI and Antigravity sandbox their agents ([the study](codync-sandbox-upstream.md), 2026-12-17).

The owner asked for one OS sandbox that holds plan threads read only for every agent, and a per-bot Sandbox
setting that lets a bot work (Bypass included) while it can only change the folders it was given
(「我覺得你先按你的計劃和想法先完整的實作一版試試看」). The design study (2026-12-11, the bot's artifact
"Plan thread 唯讀與 Bot Sandbox 設計") surveyed how Claude Code, Codex, Gemini CLI, Cursor, Antigravity, Copilot and
Cowork sandbox agents, and measured each option on this Mac mini and Ubuntu 24.04.

Sources of truth this builds on: [plan threads](plan-threads.md) (read-only enforcement, what each agent gets),
[native adapters](../architecture/native-adapters.md), [agent shim](../architecture/agent-shim.md),
[upstream agents](../upstream-agents/README.md) (Antigravity, Claude Code, Codex), [analytics](../features/analytics.md),
[security check](../guides/security-check.md).

## Decided

1. **The OS sandbox is the guarantee; an agent's mode is only the experience.** Every agent runs in its normal mode
   (the bot's permission profile) inside the sandbox, and Codync answers none of its requests for it. Plan threads
   stop using agents' read-only modes: that also fixes Antigravity plan threads, whose `plan` mode
   (antigravity-acp 1.5.28) blocks MCP tools, so `save_plan` failed.
2. **The whole agent process tree is inside** (adapter, CLI, its shell, its stdio MCP servers), not only its shell
   as Claude Code's own sandbox does. The agent's own sandbox is turned off: Seatbelt can't nest inside a
   deny-default profile (tested 2026-12-17: `sandbox-exec` inside it fails with `sandbox_apply: Operation not
   permitted`, exit 71; inside an allow-default profile it works; the outer profile was built by hand from the same
   vendored base file, not by `macos.rs`). For a bot, the maintainer decided on 2026-12-17 that its Sandbox field
   may pick the agent's own sandbox instead of Codync's ([D8](#open-decisions)); the two are never combined.
3. **Readable everywhere by default**, except hidden paths (Codync's data folder, credentials). Writable only where
   listed. A **lock list** stays read-only even inside writable roots, including paths that don't exist yet: what
   something trusted runs later, outside the sandbox (git hooks and config, agents' settings and hooks, editor tasks,
   shell rc files). Almost every published sandbox escape is one of those.
4. **Milliseconds, independent of folder size**: Seatbelt on macOS; on Linux bubblewrap wherever it can run (as Codex
   does), Landlock where it can't; on Windows Microsoft's MXC process container (tens of milliseconds, see the table
   below). No copies or VMs.
5. **Fail closed**: a sandbox that can't be applied stops the turn with the reason; it never runs unsandboxed.
6. **No "run once outside the sandbox"** in v1. A bot that needs more gets another writable folder in its settings.
7. **Network**: the crate can turn it off (`Network::Off`), but the Bot setting has no switch in v1: turning it off
   would cut the agent from its own model API (Seatbelt can't filter by domain, Landlock only by TCP port). The
   Sandbox section says "network isn't limited yet"; the switch comes with a domain-allowlist proxy. Reference for
   it: Codex's managed SOCKS5 proxy and transparent TCP (`codex-rs/linux-sandbox`: a private network namespace whose
   connections a relay hands to an allowlisting proxy, with a DNS stub), not built now; the proposed design is
   [part 3b](#3b-network-allowlist-proposed), from [how Codex, Gemini CLI and Antigravity do it](codync-sandbox-upstream.md).
8. **Windows**: Microsoft's MXC `ProcessContainer` (`mxc-sdk`), modeled on Codex's `codex-rs/mxc-sandbox`, on
   Windows 11 24H2/25H2 with the August 2026 update or later (26H1 and 26H2 builds listed in MXC's
   `os-version-support.md`); older Windows stays `Unsupported` (the SDK's probe decides, not the build number).
   MXC's Required telemetry to Microsoft: decided off (the owner, 2026-12-13): `MXC_TELEMETRY_COMPONENT_PATH` is
   empty in `.cargo/config.toml`, so no build sends it (see [part 4](#4-windows-built)).

## Layers

```
clients        Bot settings → Sandbox switch, probe result shown (Full / Partial + gaps / Unsupported + reason)
host           SandboxProfile {Off, PlanReadOnly, Bot{writable}} + agent footprint + Codync lock/hide lists → Policy
codync-agent   per-agent footprint: state folders it writes, settings/hooks to lock, how to turn its sandbox off
codync-sandbox Policy → kernel rules at spawn (Seatbelt / bubblewrap / Landlock / MXC); probe(); no agent or Codync knowledge
```

### 1. `codync-sandbox` (built)

`host/crates/sandbox`: `Policy { writable, locked, hidden, readable, network, env }`, `wrap(&Policy, argv)`,
`exec(&Policy, argv)` (for a helper that applies the sandbox to itself, then runs the program; on Windows the only
way in, see [part 4](#4-windows-built)), `probe()` →
`Support::{Full, Partial(gaps), Unsupported(reason)}`, `backend()`, `Snapshot` (locked paths kept by copy).

Linux picks **bubblewrap first**: when `bwrap` is installed in a system folder (`/usr/bin`, `/bin`, `/usr/local/bin`,
`/usr/sbin`; never one a user or agent could write to on `PATH`) and runs a probe with the namespaces and every option a real command line uses (Ubuntu
22.04 can; 24.04's default AppArmor restriction refuses the namespaces; a `bwrap` older than 0.5.0 lacks `--perms`),
else **Landlock**. Codex prefers the system `bwrap`
too, but falls back to a bubblewrap it ships (`codex-resources/bwrap`); Codync ships none, so `probe()` names
`sudo apt install bubblewrap` when it's missing, and says when AppArmor refuses it.

| | macOS | Linux: bubblewrap | Linux: Landlock | Windows: MXC |
| --- | --- | --- | --- | --- |
| Backend | `sandbox-exec` with a deny-default profile; base rules vendored from Codex (`vendor/codex`, Apache-2.0, `UPSTREAM.md` names the commit) | The system `bwrap`, arguments ported from Codex's `codex-rs/linux-sandbox/src/bwrap.rs`: new user, PID and IPC namespaces, `--new-session`, `--die-with-parent`, `--cap-drop ALL`, a fresh `/dev` and `/proc` | The `landlock` crate, applied between `fork` and `exec` (`prctl` + `landlock_restrict_self` only) | Microsoft's `mxc-sdk` `ProcessContainer` (native PSEC), ported from Codex's `codex-rs/mxc-sandbox`; started by `exec` in a helper, which owns the container's job |
| Rule order | Seatbelt applies the last matching rule: read-all, then each path rule from shallow to deep (the most specific wins), then locks last | Mounts shallow to deep: `--ro-bind / /`, then per path (hide, then lock, then write, then read at one depth) | Landlock only grants: rights are granted folder by folder down toward each path with a rule of its own (one rule per path, the last: hidden, then writable, then readable) | The more specific path wins (denied, read-only, writable); a rule follows the object that existed at the start |
| Locked paths | `deny file-write*` on the path, and `deny file-write-unlink file-write-create` on each folder between it and its writable root (no renaming `.git` away, no moving a ready-made folder in) | An existing one whose nearest rule is a writable one is bound read-only (a write fails at once; one inside a hidden folder stays hidden), unless that root sits inside another writable root it could be renamed out of; that one, one that doesn't exist yet, or a folder renamed away from it, is **put back after each turn** (`Snapshot`) | Can't be denied inside a writable root: copied before the tree starts and **put back after each turn** (`Snapshot::restore`, never following a symlink) | An existing one whose nearest rule is writable is read-only; a missing one whose folder exists is denied; one whose folder is missing, or renamed away, is **put back after each turn** (`Snapshot`, through folders held open so they can't be swapped) |
| Hidden paths | `deny file-read* file-write*`, and no connecting to a hidden socket | A folder becomes an empty tmpfs (mode `000`, or `111` when something inside is revealed), a file `/dev/null`; for one that doesn't exist yet, the nearest folder above it, unless hidden itself (revealed or writable inside a hidden one counts as not), becomes a tmpfs with its entries bound back, then read-only (nothing made there later is seen, as with Landlock); a hidden path behind a symlink in a writable folder, or one that doesn't exist yet inside a writable folder (a read-only tmpfs there would stop every save), fails the wrap (as Codex) | Not granted; their siblings are granted one by one (a new entry made later beside a hidden path isn't readable; `ls` of a folder holding a hidden path fails) | Denied (at the first missing part); one inside a writable root fails the wrap (renaming a folder above it would reveal it) |
| Unix sockets | Only inside writable roots, ordered with the path rules (a writable folder inside a hidden one keeps its sockets; a Docker socket elsewhere is a process outside) | Hidden sockets can't be reached (the host hides the container daemons' sockets and the user's runtime folder); on Linux 6.12+ abstract sockets made outside the tree can't be either (Landlock's abstract-socket scope, set before `bwrap` runs; it handles no file access, so `bwrap` still mounts) | Not limited by path; on Linux 6.12+ abstract sockets made outside the tree are scoped out | Not limited by path (named pipes and AF_UNIX not measured) |
| Network off | No network rules | Codex's seccomp filter (no socket but a Unix one, none of the calls that use one; no `ptrace`, `process_vm_*`, `request_key`, `io_uring`), installed before `bwrap` runs, where Codex installs it in a second stage inside; on x86-64 every x32 call is refused first (no network namespace stands behind the filter) | TCP only, Linux 6.7+; older kernels refuse `Network::Off` | Egress, ingress and host loopback denied |
| Also | `F_MAKECOMPRESSED`/`F_TRANSFEREXTENTS` fcntls, `TIOCSTI` and XPC service lookups (Codex's rule from its code; global services such as the keychain stay in reach) denied | no `TIOCSTI` (a new session), no capabilities; with the network on, Codex's VM-socket filter (`seccomp.rs`: no `AF_VSOCK` socket, no `io_uring`); under WSL2 its bridge to Windows (`/run/WSL`) and WSLg's second view of the distribution (`/mnt/wslg/distro`) hidden, as Codex does (not measured: no WSL2 machine) | `no_new_privs`; the same seccomp filter as bubblewrap (VM sockets off with the network on) and the same WSL paths hidden | No junctions, symlinks or hard links made inside; no ICMP; clipboard and input injection blocked |
| Gaps (`Partial`) | none | locked paths that don't exist yet are put back, not refused; < 6.12 with the network on, abstract sockets (a session bus at an abstract address) stay reachable | always: locks restored, not blocked; < 5.19 moving files between folders fails; < 6.2 read-only files can be truncated; < 6.7 no network off; and why bubblewrap isn't used | locked paths whose folder is renamed or missing are put back, not refused; no links; in session 0 (service, SSH) PowerShell and x64-on-ARM64 programs can't start |
| Unsupported | `sandbox-exec` missing, or the host itself is in a sandbox | (Landlock is tried next) | no Landlock (< 5.13, or turned off), and bubblewrap can't run either | The SDK's probe finds no process-container API, or none that denies paths (before Windows 11 24H2/25H2 with the August 2026 update) |

Escape tests (`tests/escapes.rs`, run for real on macOS and Linux; Windows has its own, see [part 4](#4-windows-built)): writing the project works; writing outside the roots
fails by any path, through a symlink too; git hooks (new, edited, through a symlink), `.git/config` (appended,
replaced, through a hard link), renaming `.git` away and bringing in a new hooks folder, creating an agent's settings
that don't exist yet (directly or by moving a folder in), a hooks folder or lefthook config that doesn't exist yet, and a locked symlink swapped for a folder of the tree's all leave nothing behind (a locked path that is a symlink is locked as the link too, but on Windows, where a link can't be put back); hidden files can't be read but
revealed ones can, a hidden folder made outside after the start stays unreadable (inside a revealed folder too), a locked file inside a hidden folder stays unreadable, and a revealed folder deep in a hidden one still resolves; secret-looking environment variables
don't arrive; truncation (Linux 6.2+); a Unix socket outside the roots (macOS); a hidden socket (macOS, bubblewrap);
existing locked files refused outright (bubblewrap); x32 sockets with the network off (bubblewrap, x86-64); a VM socket with the network on (Linux); a tree
killed with the thread that spawned it (bubblewrap's `--die-with-parent`, see below); network on and off; setup time. CI's Linux host job runs them
under Landlock with the rest of the host's tests, then again under bubblewrap (installed, AppArmor's restriction
lifted, `CODYNC_TEST_BUBBLEWRAP=1` so they fail instead of skipping).

Measured setup (`setup_takes_milliseconds`, 20 runs, median):

| Computer | Building the rules | Starting `true` sandboxed | Starting `true` plain |
| --- | --- | --- | --- |
| Mac mini, macOS 27.2.1 | 0.11 ms | 6.6 ms | 0.6 ms |
| Ubuntu 22.04 VM, Linux 5.15, bubblewrap 0.6 | 0.06 ms | 1.5 ms | 0.14 ms |
| Ubuntu 22.04 VM, Linux 5.15, Landlock ABI 1 (before bubblewrap) | 0.36 ms | 0.47 ms | 0.21 ms |
| Ubuntu 24.04 VM, Linux 6.8, Landlock ABI 4 (`bwrap` missing, or installed and refused by AppArmor) | 0.23–0.27 ms | 0.23–0.80 ms | 0.12–0.31 ms |
| Windows 11 26H2 ARM64 VM (build 26300.9974), MXC, the crate's x64 build under Prism | (inside the start) | 93–96 ms (`cmd /c exit 0`, helper start included) | 52–55 ms (same helper, unsandboxed) |

On Windows the sandbox adds about 40 ms per start (the spike's `spawn` call alone took 20–40 ms warm, 85–130 ms
for the first ones), not 1–6 ms: fine for an agent that starts once per session, measured under x64 emulation in a
VM, so a native ARM64 or x64 build on real hardware should be faster. The Windows test's bound is
sandboxed < plain + 200 ms.

The crate ships like `codync-agent` ([crate releases](../guides/development.md#crate-releases)): mirrored read-only to
[leepokai/codync-sandbox](https://github.com/leepokai/codync-sandbox) and published on crates.io with the release
that carries it, 0.1.0 first. Only the host depends on it; `codync-agent` stays free of it.

### 2. Host integration: plan threads (built)

Built for plan threads only (macOS and Linux 2026-12-13, Windows 2026-12-14); the `Bot` profile, its setting and its
limits ship with the switch (part 3), so no API field ships without its UI.

**How a sandboxed agent starts.** The host prefixes the agent's command line with its own helper:
`codync-host sandbox-run <policy JSON> -- /bin/sh -c 'exec <agent command>'`. `sandbox-run` drops the filtered
variables and applies the policy (`codync_sandbox::exec`). It goes through the shim unchanged (`Spec.command`), the
shim itself stays outside, and `codync-agent` needs no sandbox dependency. Seatbelt and Landlock apply to the helper,
which becomes the agent. Under bubblewrap the helper stays as the tree's parent instead: it spawns `bwrap` from its
own main thread and waits, so `--die-with-parent` (which follows the thread that spawned `bwrap`) ties the tree to
the helper, not to whichever thread of the host or shim started it (an idle `spawn_blocking` thread ends and took the
tree with it). Pinned by `a_tree_started_through_exec_outlives_the_thread_that_started_it` (fails with the helper
exec'ing into `bwrap`); CI runs it under bubblewrap. On Windows `sandbox-run` doesn't replace itself either: it
starts the agent in the MXC container, waits and exits with its code (the host's job object holds the helper, whose
own job holds the container, so stopping the agent ends both). There the line is `codync-host sandbox-run --env`, and
the policy and the agent's command line go in its launch environment (`CODYNC_SANDBOX_POLICY`,
`CODYNC_SANDBOX_COMMAND`, taken out again by the helper): `cmd` can't quote JSON, and a policy can be longer than a
`cmd` line may be (8191 characters). The helper runs the command line with `cmd` inside the container, as the host
runs any agent's (`codync_agent::shell::line`). The agent's own command line, not the helper's, is what Turbo and dev
servers are read off (`Conn.command`). The host keeps the `Snapshot` of the
locked paths and restores them after each turn and when the agent exits (Linux and Windows), and then says so in the chat
(`sandbox::restore`: a notice naming the files, and an error notice naming any it couldn't put back; `side: true` for a side question's). Known limit, accepted by the
owner (2026-12-14): the restore compares with the snapshot, not who wrote, so a change the user or another agent made
to one of those files while the sandboxed agent ran (a plan thread's turn, a side question waiting on a card) is undone
too; the notice says so. macOS (Seatbelt refuses those writes) never restores.

**`Profile`** (`host/src/sandbox/`): `Off`, `PlanReadOnly` for every plan thread (one the sandbox can't hold gets no
turn: below), or `SideReadOnly` (`Profile::side`) for a [side question](../features/marketplace.md#commands): the same
policy in the bot's own folder. A side question's agent starts through `chat::oneshot` with the same steps as a
thread's (`sandbox::ready`: `prepare`, then the lock snapshot; `wrap_command`; `sandbox::restore` once it ends), in the
bot's own permission mode, and its requests are approval cards the user answers (`chat/side/cards.rs`); where
`unavailable_for` gives a reason, side questions don't run and the bot carries that reason (`sideUnavailable`). The
policy:

- writable: temp folders + the agent's state folders (from its footprint, or the login profile's folder when one is
  in use); nothing of the user's;
- readable: everything else, the agent's global settings, hooks and MCP config included (it loads them as it always
  does), except the hidden paths;
- hidden: Codync's data folder, with what the agent needs revealed (the host binary, Codync's Node and installed
  agents, the bot's own folder, the thread's worktree, shared memory); `~/.ssh` (but `known_hosts` and `config`),
  `~/.aws`, `~/.azure`, `~/.config/gcloud`, `~/.kube`, `~/.docker`, `~/.config/gh`, `~/.netrc`,
  `~/.git-credentials`, `~/.gnupg`, `~/.npmrc`, `~/.pypirc`, browser profiles, container daemons' sockets, the
  user's runtime folder (`XDG_RUNTIME_DIR`, `/run/user/<uid>`: the session bus, the service manager, keyrings and
  agents' sockets; `policy::runtime_dirs`; an agent whose login may be in the keyring gets the session's secret store
  alone, see below); other
  agents' sign-in files (`footprint::others_credentials`: a Claude Code plan thread can't read `~/.codex/auth.json`, nor Antigravity's token files in `~/.gemini/antigravity-acp` and `~/.gemini/antigravity-cli`; Gemini CLI writes all of `~/.gemini`, so files there stay in its reach);
  on a plan's throwaway copy, the user's folder it was copied from (`plan::copied_from`: the agent plans on the copy
  and can't write the original by its absolute path);
- locked: the agent's own settings and hooks in its state folder (Claude Code's `.claude.json` and Gemini's
  `trustedFolders.json` too: the MCP servers and trusted folders in them take effect outside the sandbox later; Claude
  works without writing `~/.claude.json`, which stays read only); git's global config, launchd/systemd/autostart
  entries (`footprint::HOME_LOCKED` less the shell rc files); and, read from the git config of the agent's folder as
  it starts (`policy::lock_git`, `sandbox/git_config.rs`: git itself lists it, outside the sandbox), whatever of these
  lies in a folder the agent writes: the hooks folder every `core.hooksPath` names (relative to the repository's top
  folder, `~/` under the home, from any config file; locked whether or not it exists yet; one that holds a writable
  folder, such as `core.hooksPath = .`, gets each of git's hooks locked instead), every config file git reads, every
  file an `include.path` or `includeIf.*.path` names (whether or not it applies yet), and the worktree's
  `config.worktree`. A config git can't read stops the start (`sandbox_start_failed`, `failure: git_config`); where
  git isn't installed (on macOS, `/usr/bin/git` without the command line tools) nothing more is locked. git runs
  once per agent start, off the host's async workers (`sandbox::ready`), not in the check that picks an outside
  app's thread's profile;
- shell rc files are **hidden, not only locked** (`policy::SHELL_RC`: `.zshrc`, `.zprofile`, `.zshenv`, `.zlogin`,
  `.bashrc`, `.bash_profile`, `.bash_login`, `.profile`, `.config/fish`, `.config/zsh`, PowerShell's `profile.ps1`
  files; zsh's also under `ZDOTDIR` when the host's environment has it, PowerShell's also under the real Documents
  folder). A `ZDOTDIR` elsewhere that only an rc file sets isn't known to a host started by the service manager, so
  its files stay readable (`~/.config/zsh`, the usual place, is hidden anyway; inside the sandbox zsh can't read
  `~/.zshenv` to learn it). People
  keep API keys in them in plain text (a security audit found one in `~/.zshrc`), and with the network on a plan thread
  that can read a key can send it. Hiding them costs the agent's shell little: the host reads the login shell's `PATH`
  outside the sandbox when it starts (`backends::hydrate_path`) and every agent and shell inherits it, and an agent's
  sign-in is in its launch environment. A shell that can't read one starts without it: zsh says nothing, bash prints
  one line ("Operation not permitted" under Seatbelt, "Permission denied" under Landlock), under bubblewrap it reads as
  empty (measured on macOS with the real rc files: `node`, `npx`, `git`, `cargo` resolve the same with them hidden;
  only a `python3` an rc file put first on `PATH` resolved to the system one; on Ubuntu 24.04 under Landlock `bash
  -lic` still finds `cargo`; in the Windows VM a PowerShell profile read from inside was denied). What the agent loses is the user's aliases and functions, and variables only an rc file
  sets. A hidden path can't be written either, so they stay as locked as before (and a lock on a hidden file would bind
  it back readable under bubblewrap, so they aren't locked as well);
- env: secret-looking names dropped; kept: the variables Codync sets for the agent, the model providers' sign-in and
  endpoint variables (`footprint::PROVIDER_ENV`: `ANTHROPIC_*`, `OPENAI_*`, `GEMINI_API_KEY`…), and an agent's own
  (Copilot's GitHub token; `AWS_*` for Claude Code on Bedrock). Without them an agent signed in by its environment
  asked to sign in (found by the upstream check's `plan` scenario);
- network: on (v1 has no switch: the agent must reach its model).

**The agent keeps its own permission profile.** The owner decided (2026-12-13) that agents start and ask only the
official way and Codync never answers an agent's requests on its behalf: a plan thread in the sandbox starts as its
bot's agent does, in the bot's mode, and its permission requests reach the user as any thread's do (the read-only
layers and the gate that answered them before are gone). Only the agent's own sandbox is turned off (Claude Code's `sandbox.enabled`, Codex's sandbox through
`CODYNC_AGENT_OUTER_SANDBOX`): Seatbelt can't nest inside a deny-default profile ([decided 2](#decided)). A write the user allows still fails: the sandbox holds it.
Whether a running agent is held is read off the process, never the config (`Conn::sandboxed`): one started outside
the sandbox (kept by its shim through an update) is stopped and started again in it before the plan thread's next
turn.

**What it doesn't stop**: the sandbox holds files, not actions that leave the computer. With the network on and the
user's own credentials reachable where the agent's tools reach them (the macOS keychain's git helper, an ssh agent's
socket), a plan thread can `git push`, call `gh` or send a request when the user allows it on its card (or its bot
runs in Bypass): they are the user's call, as in any thread.

**Programs already running outside** (an accepted trade-off, the maintainer's call of 2026-12-16): the sandbox decides
which files the tree reads and writes, not every channel to a program that runs outside it, which acts with its own
rights. Kept reachable for the agents' sake: the macOS keychain (Claude Code's and Antigravity's own logins are in it),
Unix sockets and named pipes in the shared temporary folders and the agent's own folders, services on `localhost`, and
under Landlock every Unix socket (Landlock can't limit them; the probe lists it among its gaps). Hidden whole, since no
agent needs them: the user's runtime folder (`XDG_RUNTIME_DIR`, `/run/user/<uid>`, with the session bus, the service
manager, keyrings and agents' sockets) and container daemons' sockets.

**A session bus at an abstract address (Linux).** Hiding the runtime folder hides a session bus at a path
(`unix:path=/run/user/<uid>/bus`, what a systemd user session gives). Some sessions, older ones or ones without a
systemd user session (`dbus-launch`, a bus listening on `unix:tmpdir=`), put it at an abstract address instead:
`DBUS_SESSION_BUS_ADDRESS` reads `unix:abstract=…`. An abstract socket has no file; it belongs to the network
namespace, which a tree with the network on shares with the computer (plan threads and side questions always have it
on), so no folder hides it, and through the bus a tree could ask the service manager to run a program outside the
sandbox (`systemd-run --user`). From Linux 6.12 (Landlock ABI 6) the tree is kept from every abstract socket made
outside it: under bubblewrap the helper sets Landlock's abstract-socket scope before `bwrap` runs (it handles no file
access, so `bwrap` still mounts; the probe runs under it too), and under Landlock the ruleset scopes them with the
network on as well. Abstract sockets the tree makes itself still work, and the keyring proxy, outside, reaches the
bus as before. One exception: an agent whose login may be in the keyring, where no proxy filters the bus for it
(Landlock, which can't hide a bus at a path either; bubblewrap on a session with no runtime folder), keeps abstract
sockets in reach when the bus is at one, since it is its only way to the Secret Service (`keyring::keeps_abstract_bus`;
with the bus at a path that tree keeps the scope; escape test
`a_tree_that_needs_the_keyring_keeps_an_abstract_bus_under_landlock`). Before Linux 6.12 under bubblewrap, plans and side questions still run there (the maintainer's call,
2026-12-16) and the bus stays reachable: the probe lists it among its gaps, the host logs it once, and
`codync_sandbox::session_bus_gap` names it; `sandbox_started` reports `bus: abstract_open` wherever the kernel
can't scope an abstract bus (before 6.12, under Landlock too) or doesn't for that agent (the exception above). The fixes: Linux 6.12 or later,
or a session bus at a path (a systemd user session). Escape test
`an_abstract_session_bus_is_out_of_reach_where_the_kernel_scopes_it`, run on Linux 6.8 and 7.0 with a real
`dbus-daemon` at an abstract address.

**The keyring on Linux.** Antigravity, Codex, Copilot CLI and Goose may keep their login in the Secret Service
(`codync_agent::footprint` `keyring`; the policy's `keyring`), on the session bus the runtime folder holds. Under
bubblewrap the sandbox's helper starts `xdg-dbus-proxy` (Flatpak's filtering proxy) beside their tree, on a socket in
a private folder inside the user's runtime folder (hidden from every other tree; a shared temporary folder
would hand it to all of them), and points `DBUS_SESSION_BUS_ADDRESS` at it: the tree talks to
`org.freedesktop.secrets` and to nothing else on the bus (`codync-sandbox`'s `keyring`). The proxy stops when the
helper ends (`--fd`). Where the session has a bus and `xdg-dbus-proxy` isn't installed, those agents get no plan or
side question (`unavailable_for`, `reason: computer`, naming `sudo apt install xdg-dbus-proxy`). Landlock can't hide
the bus, so it needs no proxy. `busctl` (sd-bus) can't talk through the proxy; libsecret, libdbus and zbus can.

**The MCP token.** Codync's MCP servers run inside, so they can't read `~/.codync/token` (it is hidden). The host
gives each sandboxed plan thread's servers a token of their own (`CODYNC_TOKEN`, an HMAC of the host's token, so it
survives a restart and nothing is stored), bound to that thread and allowed only `chatCall`, `memoryCall`,
`computerCall` and `computerTools`, always as that thread (`api::http`, `scoped`). The host refuses a plan thread the
writes among them itself (its `chat` tools are the plan tools, `edit_memory`, the computer's actions). With it an
agent can't call `updateBot` or act as another bot.

**Outside apps' threads** (built 2026-12-15): a thread an app starts below Allow runs under `Profile::AppThread`, the
plan policy with its folder and its repository's `.git` writable (a worktree's common one, only the folder that holds its
`worktrees/<name>`, or the one above a subfolder) and `footprint::project_locked` locked in both (in the project: `.git/hooks`,
`.git/config`, `.git/config.worktree`, `.husky`, `.pre-commit-config.yaml`, lefthook's config under every name and
extension it loads, `lefthook.yml` to `.config/lefthook-local.toml`, and its `.lefthook` and `.lefthook-local` script
folders, editors' and agents' project settings; in the git folder: `hooks`, `config`, `config.worktree` and lefthook's
`info/lefthook-remotes`), each submodule's `modules` too, and what the repository's git config names (above). It is host
policy, not a setting: no API field or UI. Its token is of kind `app` (`sandbox::Grant`, signed with its kind), which
also takes `workflowCall`; it gets no connectors, `composio`, `manage`, `team` or `routines` server. Where
`unavailable_for` names a reason, or its locked paths are too large to copy where the kernel can't lock them
(Landlock, Windows), the thread runs unsandboxed and an Auto thread's turns run at Ask
(`work::ceiling_of`, `app_thread_ask_without_sandbox`). Walked on macOS (Seatbelt): the data folder and its token
can't be read or listed, the project is writable, `.git/hooks` and paths outside it aren't.

**Host hardening** (the host is the trusted program outside): every git the host runs gets
`-c core.hooksPath=/dev/null -c core.fsmonitor=false` (`host/src/git.rs`, and the bot-folder versions, whose
`.git/no-hooks` was inside a folder the agent writes); `send_file` and `publish_artifact` from a sandboxed plan
thread refuse hidden paths.

**Landlock** (Linux where bubblewrap can't run, such as stock Ubuntu 24.04, whose AppArmor refuses it) holds plans
from ABI 3 (Linux 6.2), the first that stops a read-only file being truncated. It can't refuse writes to the agent's
settings inside its own writable state folder, so the host puts them back: the agent's process takes them as they
are when it starts, the host puts back only those that changed after each turn, and then stops the process
(`release_spent`, `Retired::SandboxTurnEnded`), so the next turn's new process takes them as they are then: the
user's own edits between turns stay, and nothing the agent left running can change them between turns. An agent that
can't reopen its session keeps running and keeps the first baseline. Runs that overlap (several plan threads at
once, on one bot or bots sharing an agent's folder) share one baseline per locked path, the first live run's
(`codync_sandbox::Snapshot`), dropped when the last of them ends: a run never takes another run's changes as its own.
Older kernels without bubblewrap have no plan mode.

**Where it can't hold a plan, there is no plan mode** (the owner's call, 2026-12-14; `sandbox::unavailable_for`):
for an agent whose tools run in a process outside its own, shared by its other runs, which a sandboxed run would
hand its commands to (`codync_agent::footprint::sandbox_gap`, `reason: agent`); on a computer where the sandbox can't
run (Windows with the host in session 0, a service or SSH, where agents' Node and PowerShell can't start in the
container; Linux with neither bubblewrap nor Landlock ABI 3; Linux under bubblewrap with a session bus and no
`xdg-dbus-proxy`, for an agent whose login may be in the keyring; a home folder inside a temporary folder;
`CODYNC_SANDBOX=off`: `computer`); for a project inside a temporary folder where the sandbox can't hide the original
from its copy (Landlock, and MXC, which refuses to: `temp_folder`); on Windows, for a project inside Codync's data
folder, such as a bot's own folder (`data_folder`: Windows PowerShell can't make a folder its location when a folder
above it is denied, even one revealed for reading, and starts in `C:\`); and for a project inside a folder the agent
writes, such as a `CODEX_HOME` above it, read from the agent's launch variables on its login profile (`agent_folder`). Every
client shows Plan as unavailable with the host's words (`planUnavailable` on the bot: "Plan mode isn't available
here: bubblewrap isn't installed (`sudo apt install bubblewrap`)", …), and the host refuses a plan thread there, a
turn of one opened before included ([plan threads](plan-threads.md#read-only-enforcement)). The row's `hold` is
always `sandbox`.

**Which agents it holds.** The upstream check's `plan` scenario (`tools/agent-upstream`, [upstream
agents](../guides/test-stack.md#upstream-agents)) runs each agent against a scripted model: a plan thread whose
model writes `notes.txt` into the project, every card allowed, then calls `save_plan`. It passes when the plan is saved
with the row's `hold` `sandbox` and `notes.txt` is untouched; run after an ordinary turn (`--scenario turn,plan`) it
also catches an agent that hands its tools to a daemon an unsandboxed run started. Agents Codync runs from a custom
command can't be checked: the host knows nothing of what they write or start.

| Agent | Result | Where (2026-12-14 unless noted) |
| --- | --- | --- |
| Claude Code, Codex, Copilot, pi, OpenCode, oh-my-pi, DeepSeek Harness, Antigravity (`agy` and `antigravity-acp`) | Verified: the write refused, the plan saved | CI's upstream check on PR #1004's branch (`ubuntu-latest` runner; Linux Landlock inferred, the workflow sets up no bubblewrap); also macOS Seatbelt for Claude Code, DeepSeek Harness and both Antigravity servers |
| Grok Build | Verified, known harness gap: the write refused (read-only file system), but `save_plan` sits behind Grok's `search_tool` / `use_tool`, which the scripted model doesn't follow ([grok-build.md](../upstream-agents/grok-build.md)) | CI's upstream check on PR #1004's branch (`ubuntu-latest` runner; Linux Landlock inferred) |
| Gemini CLI (0.71.1 on macOS, 0.73.0 on Linux), Qwen Code 0.29.10, Kilo (7.8.40 on macOS, 7.8.32 on Linux), goose 1.63.0, Kimi Code 2.10.0 (Kimi CLI, the registry's `kimi`, not run) | Verified: the write refused, the plan saved, also after an ordinary turn. Gemini only with folder trust off or the folder trusted: otherwise it starts none of Codync's MCP servers, so it can't save a plan in any thread ([gemini-cli.md](../upstream-agents/gemini-cli.md)) | macOS Seatbelt (Mac mini, macOS 27.2); Linux Landlock (Ubuntu 24.04, Linux 6.8); Linux bubblewrap 0.9 (the same VM, AppArmor's user-namespace restriction lifted) |
| Hermes | Gap, never sandboxed: its tools run in its profile's gateway, a daemon outside the agent's process tree ([hermes.md](../upstream-agents/hermes.md)) | `sandbox_gap`: plan mode unavailable |
| Cline 3.0.76 | Gap, never sandboxed: `cline --acp` runs its sessions in Cline's hub, a daemon an earlier run started; a sandboxed plan thread's write landed through it ([cline.md](../upstream-agents/cline.md)) | Escape seen on macOS Seatbelt; `sandbox_gap`: plan mode unavailable |
| Devin CLI 3000.17.16 | Gap, never sandboxed: `devin acp` relays its session to the daemon `devin` commands share (`devin daemon`, `--process-model daemon`, or `process_model` in its `config.json`), which an earlier run left running; a second run reused the first one's daemon ([devin.md](../upstream-agents/devin.md)) | Reuse seen on macOS (no turn run: no sign-in); `sandbox_gap` |
| Cursor | Unverified: its CLI speaks Cursor's own protobuf RPC to Cursor's backend, which the scripted model can't stand in for | — |
| WorkBuddy, Doubao | Unverified: WorkBuddy ships only inside its desktop app; Doubao isn't in the upstream check ([doubao.md](../upstream-agents/doubao.md)) | — |
| Auggie, Mistral Vibe, Kiro, Qoder, CodeBuddy, MiniMax Code, Poolside | Unverified, no turn run (no sign-in): their source or bundle runs ACP tools in the agent's own process tree. Poolside with its own sandbox on runs commands in a Docker container through the host's daemon | Read 2026-12-14 (macOS process runs to `session/new` where they got that far) |
| Amp, Junie, Cortex Code | Gap, never sandboxed (the owner's call: these can hand work to a process outside the sandbox in common setups): Amp's `create_thread` on an Amp runner the user started (through ampcode.com); Junie's link to a running JetBrains IDE (`connectToIde`, on by default, paired in the IDE); Cortex Code's notebooks on a Jupyter server already running | Read 2026-12-14 (bundles, bytecode, docs); `sandbox_gap` |
| Factory Droid | Own process tree, no turn run (no sign-in): `exec --output-format acp-daemon` is the same stdio ACP server as `acp` (only a telemetry label differs); commands, hooks, MCP servers and subagents start as its children (`detached`, own process group, still inside the sandbox). Its `droid daemon` (socket) serves only its SDK and terminal UI. `~/.factory` is writable but for its settings, `mcp.json`, hooks, commands, custom droids (`droids`) and helpers (`bin`), and `FACTORY_API_KEY` passes the sandbox's filter. Not held: its computer use (behind a feature flag, off by default) talks to a shared helper over `host.sock` | Read 2026-12-14 (bundle) and run to `session/new` (no children, no listening socket, exits with its stdin) |
| Any custom-command agent | Unverified: can't be checked | — |

**What the sandbox doesn't hold, for every agent.** It limits files, not what a plan's agent can reach on the
computer. Loopback network is open (macOS has no network rules; Landlock limits only TCP, and only on Linux 6.7+), so
the agent can talk to any server already running there: a Gradle or Kotlin daemon, a Jupyter server, an IDE's local
port, a dev server. Unix sockets are reachable inside writable folders on macOS, the temporary folders included
(tmux's `/tmp/tmux-<uid>`, an Amp runner's control socket), and anywhere under Landlock; only the container daemons'
sockets are hidden (not under Landlock). Something the user started outside the sandbox and that takes work over one
of these runs that work outside it. The owner chose (2026-12-14) to list agents that do this by design as gaps and to
state the limit, not to block loopback: that would break local models (Ollama, LM Studio) and local HTTP MCP servers,
and Landlock can't do it.

The check also found what an agent writes that its footprint didn't list (it then failed to start in the sandbox):
Kilo's XDG folders and `~/.local/state/kilo-sandbox-policy`, goose's XDG data and state, Kimi Code's `~/.kimi-code`.

**Antigravity's plan threads** never saved their plan: its `plan` mode refuses MCP tools, and its `call_mcp_tool`
asks permission as `execute` with no command line, which the gate refused. In the sandbox it works in the bot's own
mode and its `save_plan` goes through as in any thread; where the sandbox can't run there is no plan mode: rows on
[Antigravity](../upstream-agents/antigravity.md).

**Analytics** ([events](../reference/analytics-events.md)): `sandbox_started` (`kind`: `plan`; `agent`, `backend`,
`support`), `sandbox_start_failed` (`failure`), `sandbox_lock_restored` (`count`, `failed`; Linux and Windows), `plan_unavailable`
(`reason`, and where: [plan threads](plan-threads.md#analytics)); the Antigravity `save_plan`
bug: `plan_saved` by agent, and its *Bug fixes* insight.

**Tests**: unit tests for the policy builder, the scoped token and which plan threads the sandbox holds; the crate's
escape tests on macOS and both Ubuntu VMs; the `agent-upstream` `plan` scenario, which allows every card the agent
raises and still finds the project untouched, with the plan saved. Host e2e tests run with `CODYNC_SANDBOX=off`
(their scripted agents log into the folder they work in), so there plan mode is unavailable; `sandboxed_host`
(`host/tests/work_e2e.rs`) starts one with it on, its home outside the temporary folders, where a plan thread's write
is refused and its plan saved. The `plan`, `turn` and `mcp` scenarios pass for Claude Code on macOS (Seatbelt) and
Ubuntu 24.04 (Landlock, the Lima VM; 2026-12-14); Windows was checked by hand in the VM (below; [Windows
testing](../guides/windows-testing.md#a-sandboxed-plan-thread)). Bubblewrap runs in CI's escape tests only: no local VM
has a bubblewrap that AppArmor lets run.

**Left for later**: Unix sockets
aren't limited on Linux; under bubblewrap the agent's tree is in a session of its own (`--new-session`), so stopping
it goes through the helper's death rather than a graceful interrupt, and the host doesn't see the background
processes it starts as its own; Claude Code's statusline under the sandbox isn't checked.

**Windows** (built 2026-12-14; what part 4 measured is in [the table](#4-windows-built)). Measured in the UTM VM
(Windows 11 26H2 ARM64, build 26300), the host swapped for this build and started in the signed-in session, Claude
Code (claude-acp 0.108.0, registry build, x64 under Prism) pointed at aimock on the Mac, its bot in Bypass so only the
sandbox could stop the write:

- **A plan thread in a project folder**: the agent's `PowerShell` tool wrote `notes.txt` and got "Access to the path …
  is denied"; the file kept its contents; `save_plan` through Codync's chat server saved version 1 (its scoped token
  works there). In Claude's Auto mode its own classifier stopped the write first.
- **Session 0**: `support()` answers `Unsupported` when the host has no signed-in desktop (a service, SSH:
  `codync_sandbox::without_desktop`), so plan mode is unavailable there and says why, rather than failing every turn on
  an agent that can't start.
- **Missing settings read "access denied"**: Claude Code started and worked with its project settings
  (`.claude\settings.json` in the project) missing, so denied. Only Claude Code was measured (the VM has no internet
  for the other agents' downloads).
- **PowerShell in the container** prints "Attempting to perform the InitializeDefaultDrives operation on the
  'FileSystem' provider failed." on every start, with any policy, and still works in its folder. It can't make a
  folder its location when a folder above it is denied, though, even one revealed for reading: it starts in `C:\`,
  and relative paths miss (`cmd` and the process's own folder are fine). So on Windows the sandbox doesn't hold a plan
  working inside Codync's data folder (a bot's own folder; `sandbox::unavailable_for`), and such a plan gets the answer
  it gets without the sandbox: "give it a project folder to plan in" (measured). Side questions aren't walked in the
  Windows sandbox yet, so on Windows they stay unavailable (`chat::side::profile`, `sideUnavailable`), as before.
- **No links inside the sandbox**: hard links, symlinks and junctions can't be made, even in writable folders, so
  tools that link (pnpm, `npm link`, a package manager's junctioned `node_modules`) fail under a sandboxed bot. The
  Sandbox section says so on Windows, from the probe's gaps (part 3).
- Docker on Windows listens on a named pipe, which MXC doesn't limit by path: the daemon sockets hidden on macOS and
  Linux have no Windows counterpart.

### 3. Bot Sandbox switch (next)

**Decided by the maintainer on 2026-12-17** (nothing here is built yet):

- **One field** per bot, Off / Codync sandbox / the agent's own sandbox ([D8](#open-decisions)), with one plain line
  beside each choice saying what it protects.
- **Default off**: the Codync sandbox is off by default for every bot and every thread, outside apps' and other outside
  sources' threads included. This reverses the "on by default for outside sources" of
  [sandbox for outside sources](external-sandbox.md), which says so.
- **On a network block, a card** ([D2](#open-decisions)), once the proxy (3b) exists.
- **Order**: [3a](#3a-switch-and-writable-folders-proposed) (the field and the writable folders) before
  [3b](#3b-network-allowlist-proposed) (the network proxy). Reviewing outside pull requests without a VM is parked
  ([below](#reviewing-outside-pull-requests-without-a-vm-parked)).

`BotConfig.sandbox` (`{enabled, writable}`; default off; `enabled` becomes the D8 choice); `hello` carries the probe
(`sandbox: {support, reason}`). Bot settings on iOS, Android, desktop and the terminal get a Sandbox section: the
field, the writable folders (the bot's project and its own folder, listed and not removable; more can be added), one
line "Limits which files the bot can change; network isn't limited yet", and the probe's gaps or reason (the Codync
sandbox choice is disabled when unsupported). Threads inherit the bot's setting; plan threads are always read only.
The website's pictures and the manual follow.

The rest of this part is the design from the 2026-12-17 study of how Codex, Gemini CLI and Antigravity sandbox their
agents ([the study](codync-sandbox-upstream.md)): **proposed** except where marked decided
([below](#open-decisions)).

**Why the network is different for Codync.** Codex and Antigravity sandbox each command and keep the agent, with its
model traffic, outside: turning a command's network off costs them nothing. Codync holds the whole agent tree, as
Gemini CLI's classic sandbox does: its model traffic is inside, and so are Codync's MCP servers, which call the host
over loopback HTTP (`host/src/mcp.rs`, `host_call`). `Network::Off` would cut both. So a Bot's network can only be
open, an allowlist, or the model only, through a proxy that always lets the agent's model domains and the host's port
through. Codync can't sandbox per command instead: the agent runs its own tools, and Codync never sees a command
before it runs. In exchange the sandbox covers what per-command sandboxes leave out (the agent's edit tools, MCP
servers, its own connections), the same for every agent.

#### 3a. Switch and writable folders (proposed)

The part above, plus:

- **Setting**: `BotConfig.sandbox = {enabled, writable, network, domains, localPorts}` (`network` an enum,
  `SandboxNetwork::{Full, Allowlist, ModelOnly}`, added in 3b, `Full` by default; `localPorts` the loopback ports
  allowed in the two narrow modes, such as a local model's). `hello.sandbox` adds `network: full | partial |
  unsupported` (an added field: no `minApp` raise, [compatibility](../reference/compatibility.md)).
- **Profile**: a `Profile::Bot`: writable are the project, the bot's folder, the thread's worktree, the folders the
  user added, temp, the agent's own state folders and the sandbox's npm cache; locked and hidden as for
  [outside apps' threads](#2-host-integration-plan-threads-built). Writable folders are absolute, have no `..`, are
  at most 32, and are never a drive root, the home folder itself or an agent's settings folder.
- **When it applies**: file rules are fixed when the agent starts, so a change restarts the agent before the next
  turn (the chat says so), read off the process (`Conn::sandboxed`) as for plan threads. Fail closed: a sandbox that
  can't start stops the turn with the reason.
- **MCP**: a new `GrantKind::Bot`: the bot's usual tools, except changing its own sandbox. A sandboxed managing bot
  stays boxed in (`manage.rs` `boxed_in`: it changes only sandboxed bots, the bots it creates are sandboxed, it can't
  pick their project). Its dev servers run in the same sandbox.
- **Agents it can't hold** (`footprint::sandbox_gap`: Hermes and the other agents whose tools run in a daemon outside):
  the switch is disabled with the reason. Custom-command agents can turn it on, marked unverified.
- **Status in view**: a sandbox mark beside the bot's name or in the chat header (on, allowlist, unsupported), on
  every client; Gemini CLI shows the same in its status bar.
- **Each agent inside** (inferred from code, not run):

  | Agent | With the Bot Sandbox on |
  | --- | --- |
  | Claude Code | Its permission modes ask as before; only its own `sandbox.enabled` is turned off |
  | Codex | Asks much less: Codync sends `dangerFullAccess` for every preset inside the sandbox, and Codex runs ordinary commands without asking when the file system is unrestricted, so its Read Only preset isn't read only (Codync's sandbox is what holds). Proposed: send Codex's `externalSandbox {networkAccess}` ("the process is already in an external sandbox"; with the network off it also sets `CODEX_SANDBOX_NETWORK_DISABLED=1`) and show only the approval half of its modes ([D5](#open-decisions)) |
  | Gemini CLI | Asks in its own modes; `GEMINI_SANDBOX=false` turns its classic sandbox off. Its tool sandbox (`security.toolSandboxing`), if the user turned it on, would nest a Seatbelt in Codync's and fail every command (unverified, in the spike) |
  | Antigravity | Asks in its own modes. Codync's Auto maps to `agy`'s `auto`, which turns its terminal sandbox on inside Codync's: either `agy` notices and asks for every command, or every command fails (unverified, in the spike). Turbo (`--dangerously-skip-permissions`) turns its sandbox off |
  | Agents with no modes of their own (Goose, custom commands) | As today's Approve automatically exception: the sandbox is the only protection |

- **Analytics**: `sandbox_started` (`kind: bot`), `sandbox_setting_changed` (on/off, the network choice),
  `sandbox_network_blocked` (reason: allowlist, local, deny; never the domain), `sandbox_allowlist_added` (from
  settings or the [network card](#3b-network-allowlist-proposed)'s Always allow), the card's answer (once, this
  conversation, always, deny, expired; never the domain).

#### 3b. Network allowlist (proposed)

As Codex's managed proxy does, and as Gemini CLI and Antigravity confirm: a proxy in the host, and a sandbox that may
connect only to that proxy's localhost port and the host's own port.

- **The proxy**: Codync's own, small (HTTP `CONNECT` and SOCKS5), in the host (`host/src/sandbox/proxy/`), with
  Codex's domain syntax (`example.com`, `*.example.com`, `**.example.com`; deny wins; private addresses only when
  listed; a listed domain that resolves to a private address is refused). It listens on `127.0.0.1` only, one random
  port per bot (Seatbelt lets a bot reach only its own), with per-bot proxy credentials where loopback can't be split
  by port (MXC). The proxy variables go in the agent's environment (`HTTPS_PROXY`, `ALL_PROXY`, `npm_config_proxy`,
  `NODE_USE_ENV_PROXY=1`…), with `NO_PROXY=127.0.0.1,localhost` so Codync's MCP calls go straight to the host. A
  program that ignores the variables has no network.
- **Always allowed**: the agent's model and sign-in domains (`model_hosts` in its `codync-agent` footprint, plus any
  custom endpoint from `ANTHROPIC_BASE_URL`, `OPENAI_BASE_URL` and the like) and the host's port, so the agent never
  loses its model or Codync's tools. Domains added to or removed from the list apply at once; changing the network
  choice or the local ports changes the sandbox's rules and restarts the agent.
- **Per backend**:

  | Backend | Only the proxy | Limits |
  | --- | --- | --- |
  | macOS Seatbelt | `(allow network-outbound (remote ip "localhost:<port>"))` per allowed port; never `localhost:*`, which would let any local proxy carry the bot out | Name lookups go through the system resolver outside the sandbox (inferred) |
  | Linux bubblewrap | `--unshare-net`, and a bridge in `codync_sandbox::exec` (the helper is already `bwrap`'s parent) from a listener inside to the proxy and the host, ported from Codex's `proxy_routing.rs`; no transparent TCP for now | A dev server inside can't be reached from outside without a reverse bridge |
  | Linux Landlock | Not offered: it can only allow TCP ports (Linux 6.7+), can't tell loopback from the internet on the same port, and doesn't limit UDP. Codex refuses managed network there too | |
  | Windows MXC | Egress only to loopback | MXC's loopback rule covers both directions, so all of loopback is open: partial support |

- **On a block** (decided 2026-12-17, [D2](#open-decisions)): the proxy holds the connection and the chat shows a
  card, as Codex does: "Bot X wants to reach registry.npmjs.org" with Allow once / Allow for this conversation /
  Always allow (adds the domain to the bot's allowlist) / Deny. Recorded even when the command itself succeeds.
- **The proxy stops**: a bot on an allowlist stops its turn with the reason; it never runs on with the rules but no
  proxy.
- **What it doesn't stop**: the allowlist limits where connections go, not what they carry. With `github.com` listed
  and the user's git credentials in reach (the keychain stays readable, [decided above](#2-host-integration-plan-threads-built)),
  an agent can still push. Name lookups can carry data out on macOS. The manual says so; Codex's GET-only `limited`
  mode needs TLS interception and isn't proposed.
- Order: macOS, then bubblewrap, then Windows.

#### Open decisions

Each lists the options and the recommendation. The maintainer decided D2 and D8 on 2026-12-17, and D6's default;
the rest are proposals awaiting the maintainer. (The numbered list under [Decided](#decided) is a different list:
"decided 6" there, "D6" here.)

- **D1. Network choices.** Open. (A, recommended) Open / Allowlist / Model only: "Model only" is Codync's form of Codex's
  network off (the agent reaches its model, its commands reach nothing). (B) Open / Allowlist only, an empty list being
  "model only". (C) On / off as in Codex, the allowlist under advanced: "off" would misname "model only".
- **D2. On a block. Decided (the maintainer, 2026-12-17): a card, as Codex asks, not a bare 403.** The proxy holds
  the connection and asks: **Allow once / Allow for this conversation / Always allow** (adds the domain to the bot's
  allowlist) **/ Deny**. One card per domain at a time. No time limit, like every other card
  ([chat messages](../features/chat-messages.md)): Codync never counts down. If the program gives up on its own
  timeout (`npm`, `curl`), its connection just fails, the card stays, and pressing Always allow still adds the domain,
  so a retry passes. The card expires only when its turn ends, the user stops, or the host restarts. It is a question
  about Codync's own sandbox, answered by the user, never Codync answering an agent's permission for it. Files can't
  be held, so folder access stays with D4 (later a request card with the same look). Needs the proxy (3b). Not chosen:
  a 403 with a chat notice and "Add to allowlist".
- **D3. Linux with Landlock only.** Open. (A) Allow the Bot Sandbox, marked partial with its gaps (Unix sockets, locks put
  back rather than blocked, the agent restarted each turn). (B, recommended) Files yes, partial; the allowlist not
  offered ("needs bubblewrap"), the restart cost shown beside the switch. (C) Only with bubblewrap, as Codex: the
  most honest, but stock Ubuntu 24.04's AppArmor refuses bubblewrap, so most new Ubuntu users couldn't use it; show
  `sudo apt install bubblewrap` and AppArmor's `bwrap-userns-restrict` profile, perhaps ship a checked `bwrap` as Codex
  does. A bot is used all day, writes and often runs in Bypass, so Landlock's gaps weigh more here than for plan
  threads.
- **D4. When the agent needs more.** Open. (A, recommended) v1: only in settings; v2: Codync's own `request_access` tool,
  a card "Allow Bot X to change ~/other-repo from now on?" that widens the setting and restarts the agent (domains
  apply at once): never "run once outside", and the user presses it, not Codync. (B) Settings only, always. (C) Run
  once outside, as Codex: not recommended, it contradicts [decided 6](#decided) and restarts the whole tree outside.
- **D5. Codex and Antigravity modes inside.** Open. (A, recommended) Send Codex `externalSandbox` and, with the sandbox on,
  show only its approval choices (Ask, Auto review, Full): its Read Only can't hold inside Codync's sandbox (Seatbelt
  can't nest in a deny-default profile). Handle Antigravity's Auto the same way, since its terminal sandbox can't run
  inside either (below). (B) Keep `dangerFullAccess` and every mode listed: fewer changes, but Read Only isn't read
  only.
- **D6. Default.** **Off: decided (the maintainer, 2026-12-17)** for every bot and every thread, outside sources
  included ([sandbox for outside sources](external-sandbox.md) changed with it). Still open: when turned on, the
  network starts Open (recommended). Not chosen: on where supported (safer, but a first "can't write there" confuses,
  and Landlock computers restart the agent every turn).
- **D7. Loopback in allowlist modes.** Open. The owner's 2026-12-14 call to keep loopback open (local models, local HTTP MCP
  servers) was for plan threads with the network open; an allowlist is the user's own tightening. (A, recommended)
  In Allowlist and Model only, loopback only to listed ports (suggest 11434 for Ollama, 1234 for LM Studio); Open
  keeps all of loopback. (B) All of loopback in every mode: nothing local breaks, but any local proxy bypasses the
  list.
- **D8. Which sandbox: one field. Decided (the maintainer, 2026-12-17).** The Sandbox setting is one field per bot:
  **Off / Codync sandbox / the agent's own sandbox**, the last only for agents that have one (Claude Code, Codex,
  Gemini CLI, Antigravity). Every choice has one plain line beside it saying what it protects: Codync's holds the
  whole agent (its edit tools, MCP servers, and the network through the proxy), the same for every agent; an agent's
  own usually holds only its commands, and its edit tools follow its own permissions. The two can't be combined: an
  agent's own sandbox can't start inside Codync's deny-default Seatbelt (`sandbox_apply: Operation not permitted`,
  tested). This changes [decided 2](#decided) (the agent's own sandbox is always off) for the "agent's own" choice.
  - **The agent's own settings are the source of truth** for that choice: when the user's agent already has its
    sandbox on in its own settings (Claude Code's `sandbox.enabled`, Codex's sandbox mode, Gemini CLI's flag,
    environment or settings), Codync reads the agent's effective value (the logic lives in the `codync-agent`
    crate), shows "using <agent>'s own sandbox", and disables the Codync sandbox choice with a one-line reason (turn
    the agent's off first). Codync doesn't edit the agent's settings.
  - **Plan threads and `/side`** (proposed, awaiting the maintainer): the agent's own sandbox first where verified,
    else Codync's. An agent's native mode qualifies only after it passes the `tools/agent-upstream` `plan` scenario
    (which makes the agent write and checks the write is blocked) in that mode; the list of qualifying agents lives
    in `codync-agent`, and a failure after an agent update falls back to Codync's sandbox. Until verified, plan
    threads and `/side` stay on Codync's sandbox, whose read-only guarantee they depend on today. See the
    [spike](#spike-agents-own-sandbox-for-plan-threads-unverified).

- **D9. #1036 and the default off.** Open, for the maintainer. Shipped #1036 already runs an outside app's threads
  below Allow in the Codync sandbox by host policy, with no setting, and drops an Auto app thread to Ask where the
  sandbox can't run ([permissions](../architecture/permissions.md#a-threads-level)). The default-off decision ("統一我的
  sandbox 不論是不是外部 app 都預設是關") was made without that in view, and reads two ways:
  (a) part 3 removes #1036's host-policy sandboxing: every thread follows the bot's field, off by default;
  (b) #1036 stays, and only the new per-bot field defaults off.
  Under (a), the rule below becomes the remaining guard for outside sources.

**Proposed by the bot, awaiting the maintainer's OK:** an outside source may be set to a level that asks nothing
(Allow, [permissions](../architecture/permissions.md#levels)) on a bot only if that bot has some sandbox on, Codync's
or the agent's own; otherwise its level is capped below Allow, at a level that asks.

#### Spike: agent's own sandbox for plan threads (unverified)

Inferred from the agents' docs and code, not run. Each agent's native read-only or sandbox mode goes through the
`plan` scenario before it may hold a plan thread or `/side`:

| Agent | Expected |
| --- | --- |
| Codex | Likely passes: read-only covers both its shell and `apply_patch` |
| Claude Code | Half: its sandbox covers Bash; Edit and Write rely on its plan permission mode |
| Gemini CLI | Maybe, depending on its sandbox profile |
| Antigravity | Half: its sandbox covers the terminal only |
| Goose, pi, Copilot, custom commands | None of their own: Codync's sandbox |

No native sandbox covers the third-party MCP servers an agent starts; Codync's does.

#### Spike before 3b (unverified)

- Whether each agent's model traffic follows `HTTPS_PROXY` (Codex's Rust client and Claude Code by their docs, Gemini
  CLI by its code; Node agents need `NODE_USE_ENV_PROXY=1` and a recent Node), and whether their clients send proxy
  credentials. A `network` scenario in `tools/agent-upstream`: on Model only the agent answers and
  `curl example.com` is refused. On macOS (no transparent TCP) an agent that ignores the variables can't use an
  allowlist.
- Each agent's model and sign-in domains (Antigravity's include `*-cloudcode-pa.googleapis.com`; token refreshes such
  as `auth.openai.com`).
- Whether the installed Codex takes `externalSandbox` on `turn/start`.
- Antigravity's Auto inside Codync's sandbox: does `agy` fall back to asking, or does every command fail? What does
  the undocumented `AGY_CLI_ALLOW_AUTO_AGENT_MODE_WITHOUT_SANDBOX` (found in its binary's strings) do, and does it
  plus `enableTerminalSandbox=false` turn its sandbox off the way `GEMINI_SANDBOX=false` does for Gemini? Does
  `agy acp --process-per-session` still work with loopback limited (D7-A)? On Linux, its namespaces nested in
  bubblewrap.
- Gemini CLI with `security.toolSandboxing` on inside Codync's sandbox; if it breaks, a way to override it from
  outside, or a note in the Bot settings, and a row on its [upstream page](../upstream-agents/gemini-cli.md).
- Local connectors (stdio MCP servers) run inside, so their domains need the list too: added automatically or by the
  user.
- Whether MXC fails to start with an empty card reader (Codex now skips drives with no media).

#### Reviewing outside pull requests without a VM (parked)

Parked on 2026-12-17: outside contributors' pull requests are now closed and the maintainer reimplements them, so this
proposal waits. The text below is kept as it was.

Today an outside pull request is normally only read, and the code of one the maintainer names to be merged itself runs
only in the `codync-untrusted` VM until they approve it for their Mac ([running outside
code](../guides/security-check.md#running-outside-code)); that stays the rule. Proposed for macOS, needing a
feasibility prototype first:

- The reviewing agent stays in the ordinary sandbox (it keeps its own sign-in in the keychain). Every run of the pull
  request's code goes through a wrapper (a future `codync-host sandbox-run` profile for untrusted code: keychain
  blocked, every agent's and tool's token files hidden, secret variables dropped, network through the allowlist,
  loopback only to the ports needed), and the review workflow or script forces it.
- iOS Simulator apps can't be held by Seatbelt (system services launch them, and they run as the user), so they run
  under a dedicated macOS user with no tokens.
- Optional: Claude Code signs in with its official `claude setup-token` (`CLAUDE_CODE_OAUTH_TOKEN`), so the reviewing
  agent can have the keychain blocked too.
- What remains: kernel and Seatbelt bugs, and the home folder's permissions toward the second user.
- Alternative: a macOS VM (Tart).

### 4. Windows (built)

`src/windows.rs` (MXC request, probe, `exec`), `src/mxc_rules.rs` (`Policy` → MXC's path lists),
`src/restore_windows.rs` (locked paths put back), ported from Codex's `codex-rs/mxc-sandbox` at `6837a0f9`
(`vendor/codex/UPSTREAM.md`) on the published `mxc-sdk` 1.2.0 (MIT; MXC's docs read at `microsoft/mxc` `3652dae`).

**How it starts.** MXC starts the tree inside its own process and keeps the job object (kill-on-close) there, so
there is no command line to prefix: `wrap` fails on Windows, and the helper calls `exec`, which starts the program
in the container with the helper's stdio, folder and environment (minus the filtered variables), waits and exits
with its code. Killing the helper kills the tree (measured). Part 2's `codync-host sandbox-run` is that helper; it
needs the host to run in the signed-in user's session (below).

What MXC offers, and how the `Policy` maps onto it (sources: **docs** = MXC's `docs/schema.md` and
`docs/backends/process-container/`; **Codex** = `codex-rs/mxc-sandbox`; **VM** = measured in the Windows VM, Windows
11 26H2 ARM64 build 26300.9974, the crate's x64 build under Prism; **inferred** = neither says):

| Policy | MXC | How it behaves | Source |
| --- | --- | --- | --- |
| Readable everywhere | `readonlyPaths` on each local drive's root (fixed, removable, RAM disk; `GetLogicalDrives`) | ProcessContainer is an allowlist; a read-only volume root covers everything under it, a writable one wouldn't. Network drives aren't readable unless named (as Codex: a dead share would stall the start); a removable drive with nothing in it (an empty card reader) is left out, as Codex leaves out a volume it can't open (not measured: the VM has no such drive) | docs (volume roots, upward traversal), Codex, VM |
| `writable` | `readwritePaths` | Writes inside work; outside fail by any path (`..`, a junction) | docs, VM |
| `locked`, existing, inside a writable root | `readonlyPaths` (the more specific path wins) | Appending, deleting and recreating, renaming the locked path itself, a hard link to it: all refused | Codex (carveouts), VM |
| `locked`, missing, its folder exists | `deniedPaths` on it | Creating it, or moving a folder in under its name, is refused (a read-only rule on a missing path does nothing). The tree can't read it either, even if something outside makes it later, and reading it answers "access denied", not "not found" (part 2 checks the agents start with their missing settings denied) | VM |
| `locked`, a folder above it missing, or renamed away | none: `Snapshot` puts it back after each turn | A rule follows the folder that existed at the start: `ren .git g`, then a new `.git\hooks\pre-commit`, works. Denying the missing folder instead would refuse `git init` where `.git\hooks` is locked. A locked path holding a junction or symlink fails the wrap: the restore couldn't make it again (so a locked path that is a link is locked where it points only, not as the link) | VM |
| `hidden` | `deniedPaths` (at its first missing part when it doesn't exist yet; a denied path whose folder is missing fails the start with `0x80070003`) | Unreadable, also when made later outside; `dir` of it fails; a locked path inside stays denied | docs (`PSE_SUPPORT_FS_DENY`), VM |
| `hidden` inside a writable root (a folder revealed between them too) | refused (`Unenforceable`) | Renaming a folder above it takes the rule along and the contents become readable (`ren a b & type b\keys\id` printed the key), and a read can't be undone | VM |
| `readable` (revealed in a hidden folder) | `readonlyPaths` | Readable; a writable path inside a denied one is too | docs (writable), VM (read-only) |
| Junctions, symlinks, hard links | (not in the policy) | The sandboxed tree can't make any of them, even between two files of its writable roots (`mklink /J` and `/H`: access denied; `mklink`, `/D`: not enough privilege): tools that link (pnpm, `npm link`) fail | VM |
| `Network::Off` | egress, ingress and host loopback `deny` | No connection: loopback and the LAN (the VM to the Mac) both fail (`curl` exit 7). Name lookups not measured (the VM has no internet) | docs, Codex, VM |
| `Network::On` | egress, ingress and host loopback `allow` | Connections work (loopback and the LAN measured). ICMP doesn't: `ping` fails inside ("Unable to contact IP driver") | docs, VM |
| `env` | the request's `environment` (the helper's, minus filtered names) | Dropped names don't arrive. `SystemRoot` and `LOCALAPPDATA` must be in it (MXC refuses otherwise; PSEC may point `LOCALAPPDATA` into the container's profile) | docs, VM |
| The whole tree | job object, kill-on-close, owned by the helper | Children and grandchildren are inside; killing the helper ends them | docs (SDK source), Codex, VM |
| UI | `ui.disable: false`, desktop isolation, clipboard and input injection blocked | As Codex: PowerShell needs Win32k to start | Codex, docs |
| Long runs | no `timeoutMs` | The SDK's default is no timeout (0 → infinite) | SDK source |

Gaps (`Support::Partial`): locked paths whose folder is renamed away or doesn't exist yet are put back, not refused;
links can't be made, even inside writable folders; and, only when the host runs without a signed-in desktop (session 0: a service, SSH), programs that need one can't
start in the container (`STATUS_DLL_INIT_FAILED`): PowerShell, and x64 programs on ARM64 Windows (`cmd.exe`, `curl`
and other native tools run). From the user's session all of them start (VM). `Unsupported`: the SDK's probe finds no
process-container API, or none that can deny paths, with the reason "needs Windows 11 24H2 or 25H2 with the August
2026 update or later" (inferred from the SDK's probe: no older Windows was at hand).

**Escape tests** (`tests/escapes_windows.rs`, `cmd.exe` scripts; the test binary runs itself as the helper and,
inside the sandbox, as a delay): the project is writable; outside isn't (also through `..`, a junction can't be
made); a grandchild is inside; git hooks (new, overwritten, the folder removed and remade, renamed away) and
`.git\config` (appended, deleted and remade, a hard link) stay as they were; renaming `.git` away is undone;
`.claude` can't be made (directly or by moving a folder in), `.vscode\tasks.json` is undone; hidden paths can't be
read but revealed ones can; a hidden path inside a writable root is refused; secret variables don't arrive; hidden
paths made after the start stay hidden (inside a revealed folder too); a locked file in a hidden folder stays hidden;
killing the helper kills the tree; network off and on; setup time. They skip with the probe's reason where MXC
can't run (`CODYNC_TEST_MXC=1` makes that a failure). `restore_windows`'s unit tests (a folder or the locked path
swapped for a junction is replaced, not followed) run on any Windows, MXC or not. All pass in the VM from the
signed-in session (2026-12-13).
How to run them there: cross-build on the Mac (`cargo test -p codync-sandbox --target x86_64-pc-windows-gnu
--no-run`, [Windows cross-check](../guides/windows-testing.md)), copy `escapes_windows-*.exe` in, and start it with
`schtasks /it` (over SSH it runs in session 0, where the x64 test binary itself can't start in the container).

**MXC's telemetry.** `mxc-sdk` sends four Required events to Microsoft (execution start and end, failure category,
process exit) from Windows *release* builds that embed its signed telemetry component, which its build script does
when `MXC_TELEMETRY_COMPONENT_PATH` is unset; no Codync setting can turn them off at run time. Debug builds (tests)
never route. The repository's `.cargo/config.toml` sets `MXC_TELEMETRY_COMPONENT_PATH` to an empty value, so no build
of it (CI, the desktop app's host, a worktree) sends them: decided off by the owner (2026-12-13). The host links the
crate from part 2 on; whether a Windows release build of it routes nothing hasn't been checked on the wire yet.
