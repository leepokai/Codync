---
description: Read before you change what the Codync sandbox holds, build its part for outside sources, or decide one of its numbered questions (decided 1 to 15, D1 to D34).
status: building
updated: 2026-12-28
---

# Codync sandbox: plan

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [3a. The field and writable folders](#3a-the-field-and-writable-folders)
- [3b. Network allowlist](#3b-network-allowlist)
- [Spikes](#spikes)
- [Reviewing outside pull requests without a VM](#reviewing-outside-pull-requests-without-a-vm)

## Goal

An OS sandbox around an agent's whole process tree, the same for every agent: a plan thread can't change the user's files, a bot can work in any mode and change only the folders it was given, and work that comes from outside this computer can't reach beyond them. Reached when outside sources' work is held at every level; plan threads, side questions, bots and outside apps' threads below Allow are.

How what is built works: [Codync sandbox](../features/codync-sandbox.md). Here "sandbox" is that OS sandbox, not a worktree's [dev sandbox](../guides/dev-app/worktree-sandboxes.md) or a cloud test sandbox.

## Decided

Numbered, and each [in full](codync-sandbox/decided.md): "decided 6" is this list, "D6" is the [open decisions](#open-decisions). Numbers aren't reused.

- 2026-12-13: **1.** The OS sandbox is the guarantee; an agent's mode is only the experience, and Codync answers none of its requests for it. Why: it holds every agent the same, and agents' read-only modes got in the way (Antigravity's blocked `save_plan`).
- 2026-12-13: **2.** The whole agent process tree is inside, and the agent's own sandbox is off. Why: that covers its edit tools and MCP servers too, and Seatbelt can't nest in a deny-default profile. Changed by 9 for a bot on its agent's own sandbox.
- 2026-12-13: **3.** Readable everywhere except hidden paths, writable only where listed, and a lock list stays read only even there. Why: toolchains read from many places, and almost every published escape is a file something trusted runs later.
- 2026-12-13: **4.** Seatbelt on macOS, bubblewrap else Landlock on Linux, Microsoft's MXC on Windows; no copies or VMs. Why: setup then takes milliseconds, whatever the folder's size.
- 2026-12-13: **5.** Fail closed: a sandbox that can't be applied stops the turn with the reason. Why: not recorded.
- 2026-12-13: **6.** No "run once outside the sandbox" in v1; a bot that needs more gets another writable folder. Why: a tree's rules are fixed when it starts, so the whole agent would have to restart outside.
- 2026-12-13: **7.** No network switch for bots in v1. Why: off would cut the agent from its own model. Replaced on 2026-12-20 by [3b](#3b-network-allowlist), an allowlist through a proxy.
- 2026-12-13: **8.** Windows uses MXC's `ProcessContainer`, with its telemetry off; older Windows is unsupported. Why: Codex's other Windows sandboxes need administrator rights. The reason for the telemetry isn't recorded.
- 2026-12-14: Loopback stays open for plan threads, whose network is open. Why: local models and local HTTP MCP servers need it. For a bot with a limited network see D7.
- 2026-12-17: **9.** One Sandbox field per bot: Off, Codync sandbox, or the agent's own, whose settings are the source of truth and which Codync never edits. Why: the two can't be combined. As built, the agent's own is shown when it is on, not picked.
- 2026-12-17: **10.** The Codync sandbox is off by default for every bot and thread, outside sources included. Why: not recorded. It reversed "on by default for outside sources" (2026-12-15); 13 is the exception.
- 2026-12-17: **11.** A blocked domain asks with a card, with no time limit, instead of a bare 403. Why: the user is often away from the computer, and a connection can be held while they answer.
- 2026-12-17: **12.** 3a (the field, writable folders) before 3b (the network). Why: not recorded. With it, [reviewing outside pull requests without a VM](#reviewing-outside-pull-requests-without-a-vm) was parked, as such pull requests are closed and written again.
- 2026-12-20: **13.** An outside app's thread below Allow stays isolated (#1036), as a setting of its own that is on by default and names the risk when turned off. Why: not recorded.
- 2026-12-20: **14.** An agent whose own sandbox is on can't be put in Codync's; the choice says what to turn off first. Why: an agent's own sandbox can't start inside Codync's.
- 2026-12-20: **15.** Turned on later, the agent's own sandbox wins, and the bot is back in Codync's once it is off. Why: the agent's settings are the source of truth (9). Settings Codync can't read leave the bot in Codync's, never with none.

## Parts

| Part | State | Pull request |
|---|---|---|
| The `codync-sandbox` crate on macOS and Linux | built | #957, #965 |
| The crate on Windows | built | #995 |
| Plan threads and `/side` read only | built | #1004, #1018, #1026, #1028 |
| Outside apps' threads below Allow | built | #1036 |
| [3a](#3a-the-field-and-writable-folders): each bot's Sandbox field and writable folders | built | #1356 |
| [3b](#3b-network-allowlist): a bot's network | built | #1362 |
| [Outside sources](codync-sandbox/outside-sources.md) at every level, under [their rules](codync-sandbox/outside-rules.md) | open | |
| The checks [left after 3b](#after-3b): the other agents' model and sign-in domains first | open | |

## Open decisions

Each with its options [in full](codync-sandbox/open-decisions.md).

Built as recommended, still the maintainer's to change:

- **D1.** A bot's network choices. Recommended: Open, Allowlist, Model only, because "off" would misname the last.
- **D3.** Linux with Landlock only. Recommended: folders yes, marked partial, no allowlist, because stock Ubuntu 24.04 refuses bubblewrap.
- **D4.** When the agent needs more. Recommended: only the settings now, later a `request_access` card that widens them, because the user decides it, not the agent.
- **D6.** The network when the sandbox is turned on. Recommended: open.
- **D7.** Loopback on a limited network. Recommended: only listed ports, because any local proxy would bypass the list.
- **D11.** Plan threads and `/side` on an agent's own sandbox. Recommended: only for agents that pass the `plan` scenario in that mode; until then on Codync's.
- **D33.** Who may change a bot's sandbox. Recommended: only the user's clients (decided for the switch of 13).

For [outside sources](codync-sandbox/outside-sources.md):

- **D10.** May an outside source ask nothing (Allow) on a bot with no sandbox? Recommended: no, its level is then capped at one that asks.
- **D12.** How Sandboxed, Not isolated and Off fit the one field, and the stored shape. No recommendation yet for today's default.
- **D13.** Does Allow run sandboxed too? Recommended: yes, because Allow on one bot isn't Allow on the whole computer.
- **D14.** A computer that can't hold it. Recommended: refuse, with Not isolated offered.
- **D15, D16.** The user's other computers too, and an "also on this computer" choice? Recommended: yes to both, outside only by default.
- **D17.** May an outside turn write the bot's memory and instructions? Recommended: no, locked.
- **D19, D20.** Hidden paths of the user's own (`.env`), and unverified agents? Recommended: not yet, with the network allowlist; allowed, marked unverified.
- **D21, D22.** Where Not isolated or Off is set, and how it is disclosed. Recommended: per bot; concrete examples, a second confirmation and a lasting mark.
- **D23, D24.** Which sources, and what the MCP API says? Recommended: all outside ones; the state with a reason and the level, never paths.
- **D25, D26.** Threads without a bot: where the setting lives, and where an app's one writes. Recommended: the computer; the folder the app gave, else its own.
- **D27, D28.** Reading, and package caches. Recommended: the whole computer but hidden paths, as toolchains read widely; private caches per sandbox.
- **D29.** The keychain. Recommended: reachable, listed as a gap, because Claude Code signs in with it on macOS.
- **D30.** A blocked write. Recommended: a notice with a link to the settings, never a card, [because](codync-sandbox/outside-rules.md#when-something-is-blocked) a prompt injection would aim for one.
- **D31, D32.** A private `TMPDIR` per thread, and no-bot folders out of the data folder on every OS? Recommended: yes to both.
- **D34.** The allowlist's defaults. Recommended: the agent's API, registries the user turns on and `github.com`; built without them, since the card adds what a bot needs and `github.com` can also send data out.

D2, D8 and D9 became decided 11, 9 and 13. D5 is settled by decided 14, D18 by [trust domains](../archive/trust-domains.md#the-one-rule) (#1116).

## Not doing

- Sandboxing each command, as Codex and Antigravity do: the agent runs its own tools, and Codync never sees a command before it runs ([how the others do it](codync-sandbox/upstream.md): [Codex](codync-sandbox/upstream-codex.md), [Gemini CLI and Antigravity](codync-sandbox/upstream-gemini-antigravity.md)).
- A sandbox mark beside the bot's name or in the chat header, and marking a custom command or Cursor *unverified* in the Sandbox section: not in the design approved for 3a. They can be put in the sandbox like any other agent.
- [Reviewing outside pull requests without a VM](#reviewing-outside-pull-requests-without-a-vm): parked with decided 12.

## 3a. The field and writable folders

The ask: a per-bot setting that lets a bot work (Bypass included) while it can only change the folders it
was given.

**Built** 2026-12-20 on iOS, Android, desktop and the terminal, marked Beta. How it works now, and its limits:
[a bot's Sandbox setting](../features/codync-sandbox.md#a-bots-sandbox-setting).

## 3b. Network allowlist

**Built** 2026-12-20 on iOS, Android, desktop and the terminal, in the same Beta section, on macOS and on Linux with
bubblewrap. How it works now, and its limits: [a bot's network](../features/codync-sandbox.md#a-bots-network).

**Why the network is different for Codync.** Codex and Antigravity sandbox each command and keep the agent, with its
model traffic, outside: turning a command's network off costs them nothing. Codync holds the whole agent tree, as
Gemini CLI's classic sandbox does: its model traffic is inside, and so are Codync's MCP servers, which call the host
over loopback HTTP. Codync can't sandbox per command instead: the agent runs its own tools, and Codync never sees a
command before it runs. In exchange the sandbox covers what per-command sandboxes leave out (the agent's edit tools, MCP
servers, its own connections), the same for every agent.

Where the build differs from the earlier proposal:

- The proxy takes HTTP only, no SOCKS5: what honors `ALL_PROXY` takes an HTTP proxy there too.
- It asks for no credentials: on macOS and under bubblewrap the kernel already lets a tree reach only its own proxy's port.
- Windows isn't offered, instead of partly: MXC opens all of loopback, where another bot's proxy or any local one
  would carry the bot out.
- `hello.sandbox` has no `network` field: each bot's `sandbox.networkUnavailable` says why it can't be limited.
- Under bubblewrap the listeners inside are made by the helper run again in the tree's network, which hands them out to
  the helper outside, rather than by a port of Codex's `proxy_routing.rs`.

## Spikes

### Agent's own sandbox for plan threads

For D11 (unverified). Inferred from the agents' docs and code, not run. Each agent's native read-only or sandbox mode goes through the
`plan` scenario before it may hold a plan thread or `/side`:

| Agent | Expected |
| --- | --- |
| Codex | Likely passes: read-only covers both its shell and `apply_patch` |
| Claude Code | Half: its sandbox covers Bash; Edit and Write rely on its plan permission mode |
| Gemini CLI | Maybe, depending on its sandbox profile |
| Antigravity | Half: its sandbox covers the terminal only |
| Goose, pi, Copilot, custom commands | None of their own: Codync's sandbox |

No native sandbox covers the third-party MCP servers an agent starts; Codync's does.

### After 3b

Measured on 2026-12-20: Claude Code's and Codex's model traffic follows `HTTPS_PROXY`. Still unverified:

- The other agents' model traffic, and their model and sign-in domains (`codync_agent::network`): a `network` scenario in
  `tools/agent-upstream` (on Model only the agent answers and `curl example.com` is refused).
- Whether the installed Codex takes `externalSandbox` on `turn/start`.
- Antigravity's Auto inside Codync's sandbox: does `agy` fall back to asking, or does every command fail? What does
  the undocumented `AGY_CLI_ALLOW_AUTO_AGENT_MODE_WITHOUT_SANDBOX` (found in its binary's strings) do, and does it
  plus `enableTerminalSandbox=false` turn its sandbox off the way `GEMINI_SANDBOX=false` does for Gemini?
- Gemini CLI with `security.toolSandboxing` on inside Codync's sandbox; if it breaks, a way to override it from
  outside, or a note in the Bot settings, and a row on its [upstream page](../upstream-agents/gemini-cli.md).

## Reviewing outside pull requests without a VM

Parked on 2026-12-17 (decided 12); kept as it was.

Today an outside pull request is normally only read, and the code of one the maintainer names to be merged itself runs
only in the `codync-untrusted` VM until they approve it for their Mac ([running outside
code](../guides/security-check/outside-code.md#running-outside-code)); that stays the rule. Proposed for macOS, needing a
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
