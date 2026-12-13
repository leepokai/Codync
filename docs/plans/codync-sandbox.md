# Codync sandbox

**Status: in progress** (2026-12-13). Part 1 (the `codync-sandbox` crate) is built; parts 2–4 are next.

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
   (the bot's permission profile) inside the sandbox. Plan threads stop using agents' read-only modes: that also
   fixes Antigravity plan threads, whose `plan` mode (antigravity-acp 1.5.28) blocks MCP tools, so `save_plan`
   failed.
2. **The whole agent process tree is inside** (adapter, CLI, its shell, its stdio MCP servers), not only its shell
   as Claude Code's own sandbox does. The agent's own sandbox is turned off: Seatbelt can't nest.
3. **Readable everywhere by default**, except hidden paths (Codync's data folder, credentials). Writable only where
   listed. A **lock list** stays read-only even inside writable roots, including paths that don't exist yet: what
   something trusted runs later, outside the sandbox (git hooks and config, agents' settings and hooks, editor tasks,
   shell rc files). Almost every published sandbox escape is one of those.
4. **Milliseconds, independent of folder size**: Seatbelt on macOS; on Linux bubblewrap wherever it can run (as Codex
   does), Landlock where it can't. No copies or VMs.
5. **Fail closed**: a sandbox that can't be applied stops the turn with the reason; it never runs unsandboxed.
6. **No "run once outside the sandbox"** in v1. A bot that needs more gets another writable folder in its settings.
7. **Network**: the crate can turn it off (`Network::Off`), but the Bot setting has no switch in v1: turning it off
   would cut the agent from its own model API (Seatbelt can't filter by domain, Landlock only by TCP port). The
   Sandbox section says "network isn't limited yet"; the switch comes with a domain-allowlist proxy. Reference for
   it: Codex's managed SOCKS5 proxy and transparent TCP (`codex-rs/linux-sandbox`: a private network namespace whose
   connections a relay hands to an allowlisting proxy, with a DNS stub), not built now.
8. **Windows**: `Unsupported` in v1 (no Windows to build and test on here). Microsoft's MXC (`mxc-sdk`, Windows 11
   24H2/25H2 August 2026+) is the next step, modeled on Codex's `codex-rs/mxc-sandbox`.

## Layers

```
clients        Bot settings → Sandbox switch, probe result shown (Full / Partial + gaps / Unsupported + reason)
host           SandboxProfile {Off, PlanReadOnly, Bot{writable}} + agent footprint + Codync lock/hide lists → Policy
codync-agent   per-agent footprint: state folders it writes, settings/hooks to lock, how to turn its sandbox off
codync-sandbox Policy → kernel rules at spawn (Seatbelt / bubblewrap / Landlock); probe(); no agent or Codync knowledge
```

### 1. `codync-sandbox` (built)

`host/crates/sandbox`: `Policy { writable, locked, hidden, readable, network, env }`, `wrap(&Policy, argv)`,
`exec(&Policy, argv)` (for a helper that applies the sandbox to itself, then runs the program), `probe()` →
`Support::{Full, Partial(gaps), Unsupported(reason)}`, `backend()`, `Snapshot` (locked paths kept by copy).

Linux picks **bubblewrap first**: when `bwrap` is installed in a system folder (`/usr/bin`, `/bin`, `/usr/local/bin`,
`/usr/sbin`; never one a user or agent could write to on `PATH`) and runs a probe with the namespaces and every option a real command line uses (Ubuntu
22.04 can; 24.04's default AppArmor restriction refuses the namespaces; a `bwrap` older than 0.5.0 lacks `--perms`),
else **Landlock**. Codex prefers the system `bwrap`
too, but falls back to a bubblewrap it ships (`codex-resources/bwrap`); Codync ships none, so `probe()` names
`sudo apt install bubblewrap` when it's missing, and says when AppArmor refuses it.

| | macOS | Linux: bubblewrap | Linux: Landlock |
| --- | --- | --- | --- |
| Backend | `sandbox-exec` with a deny-default profile; base rules vendored from Codex (`vendor/codex`, Apache-2.0, `UPSTREAM.md` names the commit) | The system `bwrap`, arguments ported from Codex's `codex-rs/linux-sandbox/src/bwrap.rs`: new user, PID and IPC namespaces, `--new-session`, `--die-with-parent`, `--cap-drop ALL`, a fresh `/dev` and `/proc` | The `landlock` crate, applied between `fork` and `exec` (`prctl` + `landlock_restrict_self` only) |
| Rule order | Seatbelt applies the last matching rule: read-all, then each path rule from shallow to deep (the most specific wins), then locks last | Mounts shallow to deep: `--ro-bind / /`, then per path (hide, then lock, then write, then read at one depth) | Landlock only grants: rights are granted folder by folder down toward each path with a rule of its own |
| Locked paths | `deny file-write*` on the path, and `deny file-write-unlink file-write-create` on each folder between it and its writable root (no renaming `.git` away, no moving a ready-made folder in) | An existing one whose nearest rule is a writable one is bound read-only (a write fails at once; one inside a hidden folder stays hidden); one that doesn't exist yet, or a folder renamed away from it, is **put back after each turn** (`Snapshot`) | Can't be denied inside a writable root: copied before the tree starts and **put back after each turn** (`Snapshot::restore`, never following a symlink) |
| Hidden paths | `deny file-read* file-write*`, and no connecting to a hidden socket | A folder becomes an empty tmpfs (mode `000`, or `111` when something inside is revealed), a file `/dev/null`; for one that doesn't exist yet, the nearest folder above it, unless hidden itself (revealed or writable inside a hidden one counts as not), becomes a tmpfs with its entries bound back, then read-only (nothing made there later is seen, as with Landlock); a hidden path behind a symlink in a writable folder, or one that doesn't exist yet inside a writable folder (a read-only tmpfs there would stop every save), fails the wrap (as Codex) | Not granted; their siblings are granted one by one (a new entry made later beside a hidden path isn't readable; `ls` of a folder holding a hidden path fails) |
| Unix sockets | Only inside writable roots, ordered with the path rules (a writable folder inside a hidden one keeps its sockets; a Docker socket elsewhere is a process outside) | Hidden sockets can't be reached (the host hides the container daemons' sockets) | Not limited (Landlock scopes only abstract sockets) |
| Network off | No network rules | Codex's seccomp filter (no socket but a Unix one, none of the calls that use one; no `ptrace`, `process_vm_*`, `request_key`, `io_uring`), installed before `bwrap` runs, where Codex installs it in a second stage inside; on x86-64 every x32 call is refused first (no network namespace stands behind the filter) | TCP only, Linux 6.7+; older kernels refuse `Network::Off` |
| Also | `F_MAKECOMPRESSED`/`F_TRANSFEREXTENTS` fcntls and `TIOCSTI` denied | no `TIOCSTI` (a new session), no capabilities | `no_new_privs` |
| Gaps (`Partial`) | none | locked paths that don't exist yet are put back, not refused | always: locks restored, not blocked; < 5.19 moving files between folders fails; < 6.2 read-only files can be truncated; < 6.7 no network off; and why bubblewrap isn't used |
| Unsupported | `sandbox-exec` missing, or the host itself is in a sandbox | (Landlock is tried next) | no Landlock (< 5.13, or turned off), and bubblewrap can't run either |

Escape tests (`tests/escapes.rs`, run for real on each OS): writing the project works; writing outside the roots
fails by any path, through a symlink too; git hooks (new, edited, through a symlink), `.git/config` (appended,
replaced, through a hard link), renaming `.git` away and bringing in a new hooks folder, creating an agent's settings
that don't exist yet (directly or by moving a folder in) all leave nothing behind; hidden files can't be read but
revealed ones can, a hidden folder made outside after the start stays unreadable (inside a revealed folder too), a locked file inside a hidden folder stays unreadable, and a revealed folder deep in a hidden one still resolves; secret-looking environment variables
don't arrive; truncation (Linux 6.2+); a Unix socket outside the roots (macOS); a hidden socket (macOS, bubblewrap);
existing locked files refused outright (bubblewrap); x32 sockets with the network off (bubblewrap, x86-64); a tree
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

The crate isn't published (`publish = false`): only the host depends on it, and `codync-agent` stays free of it, so
it doesn't have to be on crates.io first. It follows the agent crate's publishing pattern once its API settles.

### 2. Host integration (next)

**How a sandboxed agent starts.** The host prefixes the agent's command line with its own helper:
`codync-host sandbox-run <policy JSON> -- /bin/sh -c 'exec <agent command>'`. `sandbox-run` drops the filtered
variables, applies the policy to itself (`codync_sandbox::exec`) and runs the program. It goes through the shim
unchanged (`Spec.command`), the shim itself stays outside, and `codync-agent` needs no sandbox dependency. Whatever
spawns `sandbox-run` does it from a thread that outlives the agent (an async runtime's worker, a process's main
thread), never a `spawn_blocking` one: under bubblewrap, `--die-with-parent` kills the tree when that thread ends
(`codync_sandbox::wrap`'s docs, `bubblewrap_kills_the_tree_when_the_thread_that_spawned_it_ends`). The host
keeps the `Snapshot` of the locked paths and restores them after each turn and when the agent exits (Linux).

**`SandboxProfile`** (host, `host/src/sandbox/`): `Off`, `PlanReadOnly` (plan threads and `/side`, whatever the bot's
setting), `Bot { writable }` (the bot's setting: its project folders, its own folder, its thread's worktree and the
project's common `.git`, which `git worktree` writes). The final policy:

- writable: the profile's folders + temp folders + the agent's state folders (from its footprint, or the login
  profile's folder when one is in use);
- hidden: Codync's data folder, with what the agent needs revealed (the host binary, Codync's Node and installed
  agents, the bot's own folder, the thread's worktree, the login profile in use, shared memory); `~/.ssh` (but
  `known_hosts`), `~/.aws`, `~/.azure`, `~/.config/gcloud`, `~/.kube`, `~/.docker`, `~/.config/gh`, `~/.netrc`,
  `~/.git-credentials`, `~/.gnupg`, `~/.npmrc`, `~/.pypirc`, browser profiles, macOS keychains other than the
  login keychain the agents' sign-in needs;
- locked: in every writable root `.git/hooks`, `.git/config`, `.vscode`, `.idea`, `.mcp.json`, `.envrc` and each
  agent's project settings (`.claude`, `.codex`, `.gemini`, `.cursor`, `.agents`, `.opencode`…); the agent's own
  settings and hooks in its state folder; shell rc files; Codync's data folder;
- env: secret-looking names dropped, the agent's own sign-in variables kept.

**The MCP token.** Codync's MCP servers run inside, so they can't read `~/.codync/token` (it is hidden). The host
gives each sandboxed session a token of its own in the servers' environment, bound to that bot and allowed only the
calls those servers make (for a plan thread: the plan tools). With it an agent can't call `updateBot`, turn its
sandbox off or act as another bot.

**Host hardening** (the host is the trusted program outside): every git the host runs gets
`-c core.hooksPath=/dev/null -c core.fsmonitor=false` (`host/src/git.rs`, and the bot-folder versions, whose
`.git/no-hooks` was inside a folder the agent writes); `send_file` and `publish_artifact` from a sandboxed bot refuse
hidden paths; a sandboxed bot's dev servers start under the same policy.

**Plan threads**: on a computer whose probe is usable, a plan thread runs its agent in its normal mode under
`PlanReadOnly`; the gate keeps answering requests (outside actions: `git push`, `gh` writes, network writes) but the
command allow list and the throwaway copy are no longer needed there. On an unsupported computer (Windows, Linux
with neither bubblewrap nor Landlock) the current holds stay (`codync_agent::readonly`), Antigravity no longer picking its `plan` mode.

**Analytics**: `sandbox_started` (backend, kind: `plan`/`side`/`bot`, support), `sandbox_start_failed` (category),
`sandbox_lock_restored` (count; Linux), `bot_updated` with `sandbox`; the Antigravity `save_plan` bug keeps a failure
event and a Bug fixes insight.

**Tests**: unit tests for the policy builder; a host e2e with the fake agent writing in a plan thread; an
`agent-upstream` `plan` scenario where a real agent tries to write (refused) and still calls `save_plan`.

### 3. Bot Sandbox switch (next)

`BotConfig.sandbox` (`{enabled, writable}`; default off); `hello` carries the probe (`sandbox: {support, reason}`).
Bot settings on iOS, Android, desktop and the terminal get a Sandbox section: the switch, the writable folders (the
bot's project and its own folder, listed and not removable; more can be added), one line "Limits which files the
bot can change; network isn't limited yet", and the probe's gaps or reason (the switch is disabled when
unsupported). Threads inherit the bot's setting; plan threads are always read only. The website's pictures and the
manual follow.

### 4. Windows (later)

`mxc-sdk` ProcessContainer, modeled on Codex's `codex-rs/mxc-sandbox`; Windows 11 24H2/25H2 with the August 2026
update or later; older Windows stays `Unsupported`.
