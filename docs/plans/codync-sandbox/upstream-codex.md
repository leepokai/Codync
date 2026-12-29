---
description: Read when you port something from Codex's sandbox, or ask how Codex limits files and the network and leaves its sandbox. A study of 2026-12-17.
---

# How Codex sandboxes its commands

Part of [the study](upstream.md) of 2026-12-17, not kept up to date. Its labels: **code** (read in the source), **docs**
(the agent's own documentation), **strings** (found in a binary), **tested** (run on a Mac), **inferred** (follows from
the others, not run), **unverified** (needs a spike).

## Contents

- [Settings (code)](#settings-code)
- [Network: a switch and a proxy (code, docs)](#network-a-switch-and-a-proxy-code-docs)
- [Leaving the sandbox (code)](#leaving-the-sandbox-code)
- [Locked paths (code)](#locked-paths-code)
- [Limits Codex states in its code](#limits-codex-states-in-its-code)
- [What Codync ports from Codex](#what-codync-ports-from-codex)

## Settings (code)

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
  commands; let the sandbox enforce restrictions", `exec_policy.rs`). Codync's [decided 1](decided.md)
  is the same idea.

## Network: a switch and a proxy (code, docs)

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

## Leaving the sandbox (code)

A command that fails in the sandbox (`git commit`: `.git` is read only) reports the failure to the model; nothing
asks by itself. The model may run it again with `sandbox_permissions: "require_escalated"`, a justification (the
question the user sees) and an optional `prefix_rule` (`["git","commit"]`). Approved, the command runs with no sandbox
at all; "don't ask again for commands that start with …" writes a rule. Experimental gentler forms keep the sandbox
and widen it for one command (`with_additional_permissions`) or for the turn or conversation (the
`request_permissions` tool). A blocked command is recognized by text in its output (`operation not permitted`,
`read-only file system`) and, on Linux, `SIGSYS`; Seatbelt's log isn't read.

## Locked paths (code)

In writable roots only four names are read only: `.git`, `.agents`, `.codex`, `.aws` ("AWS profiles can select
credential helpers that the application executes"), also when they don't exist yet on macOS (a regex rule) and Linux
(an empty read-only folder mounted in their place); on Windows only existing ones. Since the whole `.git` is read only,
`git commit` fails in Codex's sandbox and asks to leave it. When `.git` is a file (a worktree), its `gitdir:` target is
locked too, not its `commondir`. Credentials such as `~/.ssh` stay readable on macOS and Linux, and environment
filtering is off by default (`*_TOKEN` reaches the command).

Codync's [lock list](decided.md) differs on purpose: it locks only `.git/hooks` and `.git/config`, not
all of `.git` (with no way out of the sandbox, a bot that couldn't commit couldn't finish its work), and it locks many
more names that something trusted runs later (hook managers, editor and agent settings, shell rc files), hides
credentials, and drops secret-looking variables.

## Limits Codex states in its code

- Aliases, hard links and moves made outside the sandbox afterwards, and inherited file descriptors, aren't covered by
  path rules (the same for Codync).
- Glob denies on Linux and Windows expand at start; files made later aren't denied (macOS uses a regex).
- A protected path behind a writable symlink refuses to start rather than run weaker (Codync too: fail closed).
- Windows: a missing `.git` or `.codex` isn't protected; the unelevated mode can't deny reads, and its network off is
  only environment variables.
- `CODEX_SANDBOX*` and `CODEX_PERMISSION_PROFILE` are informational; a child can change them, so they prove nothing.

## What Codync ports from Codex

| Codex | Codync |
| --- | --- |
| The three Seatbelt `.sbpl` files | Identical to Codex main |
| `seatbelt.rs`, `seccomp.rs`, `bwrap.rs` since the pinned commits | No new rules: refactors (a mount plan in `mounts.rs`), and the legacy Landlock file rules removed |
| Landlock for files | Codex main deleted it after `48056df`; Codync keeps it where bubblewrap can't run ([D3](open-decisions.md)) |
| MXC `policy.rs` since `6837a0f` | Codex now skips drives with no media or an unrecognized volume; Codync reads every removable drive's root. Whether MXC fails to start with an empty card reader is unverified |
| Managed proxy, the per-backend "only the proxy" rules, bubblewrap's bridge, the domain syntax | Part 3b's core, written anew: `codex-network-proxy` isn't on crates.io, pins `rama 0.3.0-alpha.4` and Codex's own crates, and carries TLS interception Codync doesn't need. The domain matcher can be ported (`domain_matcher.rs`, Apache-2.0, recorded in `UPSTREAM.md`) |
| Transparent TCP with a fake DNS | Not now: Linux only, a TUN device and a TCP stack; only if an agent turns out to ignore proxy variables |
| The whole `.git` read only | Different on purpose (above) |
| A bundled `bwrap` (checked by SHA-256) when none is installed | See [D3](open-decisions.md): it fixes a missing `bwrap`, not Ubuntu 24.04's AppArmor |
| Elevated and unelevated Windows sandboxes | Not taken: they need administrator rights; MXC is the direction |
| MCP servers and web search outside the sandbox, no environment filtering, credentials visible | Not taken: Codync holds the whole tree and is stricter |
