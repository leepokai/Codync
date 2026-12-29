---
description: Read before you change what the Codync sandbox takes from Codex, Gemini CLI, Antigravity or Claude Code, or when you compare it with theirs. A study of 2026-12-17.
---

# How other agents sandbox themselves

A study of 2026-12-17 for [the plan](../codync-sandbox.md) of the Codync sandbox, not kept up to date. What it says of Codync is that
day's proposal; what was built is in [Codync sandbox](../../features/codync-sandbox.md), and the decisions it fed are
[decided](decided.md) and [D1 to D34](open-decisions.md). Each agent has its page: [Codex](upstream-codex.md),
[Gemini CLI and Antigravity](upstream-gemini-antigravity.md).

Sources, and how far each was checked:

| Agent | Read | Run |
| --- | --- | --- |
| Codex | `openai/codex` main `93fa3c4` (2026-12-16), source only; the three commits Codync's port came from, for the diff in [what Codync ports](upstream-codex.md#what-codync-ports-from-codex). Its sandboxing and approvals pages only as summaries: where they disagree with the code, the code wins | Never: Codex isn't installed on the computer the study ran on, so every Codex behavior below is read from the code |
| Gemini CLI | `google-gemini/gemini-cli` main `35d7eb3` (2026-12-16): `packages/cli/src/utils/sandbox.ts`, the `sandbox-macos-*.sb` profiles, `sandboxUtils.ts`, `config/sandboxConfig.ts`, `docs/cli/sandbox.md`, `docs/examples/proxy-script.md` | Never |
| Antigravity (`agy`) | Its official pages (sandbox, sandbox for the CLI, permissions), `agy changelog`, strings in the `agy` 1.5.31 binary (a single Go executable with no source: weaker than reading code) | `agy --help`, `agy acp --help`, `agy -p "/config"` (read only: no settings changed, no model run) |

Labels below: **code** (read in the source), **docs** (the agent's own documentation), **strings** (found in a
binary), **tested** (run on the Mac mini), **inferred** (follows from the above, not run), **unverified** (needs a
spike).

## Contents

- [The one difference that decides the design](#the-one-difference-that-decides-the-design)
- [Codex and Claude Code, for outside sources (2026-12-14)](#codex-and-claude-code-for-outside-sources-2026-12-14)
- [Side by side](#side-by-side)
- [What Codync takes](#what-codync-takes)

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
([3b](../codync-sandbox.md#3b-network-allowlist)), and why "run once outside" stays out ([decided
6](decided.md)).
## Codex and Claude Code, for outside sources (2026-12-14)

An earlier comparison, made for [sandbox for outside sources](outside-sources.md).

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
- **No escalation and no "run this once outside"** ([decided 6](decided.md)): more access means another
  writable folder.
- **Credentials hidden by default.**
- **A scope choice** (outside only, or everything), because what Codync mainly guards against is outside text.

## Side by side

| | Codex | Gemini CLI | Antigravity | Codync (proposed Bot Sandbox) |
| --- | --- | --- | --- | --- |
| Holds | each command | the whole CLI (or tools only) | each command | the whole agent tree |
| Model traffic inside | no | yes | no | yes |
| macOS | Seatbelt | Seatbelt or a container | Seatbelt | Seatbelt |
| Linux | bubblewrap | containers (bubblewrap for tools only) | namespaces (none where AppArmor refuses them) | bubblewrap, else Landlock ([D3](open-decisions.md)) |
| Windows | its own (MXC, elevated, unelevated) | Low integrity level | AppContainer | MXC |
| On by default | yes (workspace) | no | the app yes; the CLI by mode (its default Auto turns it on) | no ([decided 10](decided.md)) |
| Network by default | off | open (`proxied` optional) | off | open ([D1](open-decisions.md)) |
| Allowlist | experimental built-in proxy | the user writes the proxy | built-in proxy; list = `read_url` grants | built-in proxy in the host |
| Sandbox may connect to | the proxy's localhost ports | `localhost:8877` | the proxy's port and listed local ports | the bot's proxy port and the host's port ([D7](open-decisions.md)) |
| On a block | holds the connection and asks | a bare 403 | recorded; the agent asks to leave | 403, a chat notice and "Add to allowlist" ([D2](open-decisions.md)) |
| Needs more | run once outside | restart, or the Expansion dialog | run once outside (Auto: a reviewer agent) | add it in settings; later a `request_access` card ([D4](open-decisions.md)) |
| Status shown | `/permissions`, `/status` | status bar | | a sandbox mark in the chat header (proposed) |

## What Codync takes

| From | Practice | Verdict | Where |
| --- | --- | --- | --- |
| all three | Only one localhost port per proxy open to the sandbox; the model's domain is one list entry | Already [D1](open-decisions.md)/[D7](open-decisions.md); three upstreams show it works | 3b |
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
| Codex, Gemini CLI, Antigravity | Run once outside, the Expansion dialog, a reviewer agent deciding | No: Codync can only widen settings and restart ([D4](open-decisions.md)), and never decides an agent's permissions for it ([decided 1](decided.md)) | |
