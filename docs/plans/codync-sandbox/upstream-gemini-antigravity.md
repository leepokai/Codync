---
description: Read when you compare the Codync sandbox with Gemini CLI's or Antigravity's, or run either agent inside it. A study of 2026-12-17.
---

# How Gemini CLI and Antigravity sandbox themselves

Part of [the study](upstream.md) of 2026-12-17, not kept up to date. Its labels: **code** (read in the source), **docs**
(the agent's own documentation), **strings** (found in a binary), **tested** (run on a Mac), **inferred** (follows from
the others, not run), **unverified** (needs a spike).

## Contents

- [Gemini CLI](#gemini-cli)
- [Antigravity](#antigravity)

## Gemini CLI

Gemini CLI sandboxes the **whole CLI**, like Codync, and hits the same problem: with the network off it can't reach
its own model. Its answer is the one [D1](open-decisions.md) proposes: the sandbox may connect only to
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
Codync supports both ([Antigravity](../../upstream-agents/antigravity.md), [Gemini CLI](../../upstream-agents/gemini-cli.md)).
