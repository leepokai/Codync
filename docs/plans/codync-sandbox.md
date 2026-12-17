# Codync sandbox: plan

What isn't built yet of the Codync sandbox, and every decision about it. What is built (the `codync-sandbox` crate on
macOS, Linux and Windows; plan threads, `/side` questions and outside apps' threads below Allow running in it) is
described in [Codync sandbox](../features/codync-sandbox.md); how Codex, Gemini CLI and Antigravity sandbox their
agents is [the study](codync-sandbox-upstream.md); outside sources' part of the design is
[sandbox for outside sources](external-sandbox.md).

"Sandbox" here means the OS sandbox around an agent's process tree, not a worktree's dev sandbox
([dev app](../guides/dev-app.md#worktree-sandboxes)) or a cloud test sandbox: the names collide.

## Where things stand (2026-12-17)

- **Built**: the crate, its four backends (Seatbelt, bubblewrap, Landlock, Windows MXC), plan threads and `/side`
  read only, outside apps' threads below Allow (#1036, host policy, no setting).
- **Next**: [3a](#3a-the-field-and-writable-folders), the per-bot Sandbox field and its writable folders, then
  [3b](#3b-network-allowlist), the network proxy with its card. Outside sources at every level
  ([their page](external-sandbox.md)) build on 3a.
- **Decided on 2026-12-17** by the maintainer: one field (Off / Codync sandbox / the agent's own sandbox), off by
  default everywhere, a card on a network block, 3a before 3b, the outside-PR proposal parked.
- **Open**: the [list below](#open-decisions), starting with whether #1036 stays (D9).

Sources of truth: [Codync sandbox](../features/codync-sandbox.md), [plan threads](plan-threads.md),
[permissions](../architecture/permissions.md) (levels, ceilings, outside sources), [chat messages](../features/chat-messages.md)
(cards), [native adapters](../architecture/native-adapters.md), [upstream agents](../upstream-agents/README.md),
[security check](../guides/security-check.md).

## Decided

Items 1 to 8 are the principles the built sandbox follows; 9 to 12 are the maintainer's decisions of 2026-12-17.
("Decided 6" is this list; "D6" is the [open decisions](#open-decisions) list.)

1. **The OS sandbox is the guarantee; an agent's mode is only the experience.** Every agent runs in its normal mode
   (the bot's permission profile) inside the sandbox, and Codync answers none of its requests for it. Plan threads
   stop using agents' read-only modes: that also fixes Antigravity plan threads, whose `plan` mode
   (antigravity-acp 1.5.28) blocks MCP tools, so `save_plan` failed.
2. **The whole agent process tree is inside** (adapter, CLI, its shell, its stdio MCP servers), not only its shell
   as Claude Code's own sandbox does. The agent's own sandbox is turned off: Seatbelt can't nest inside a
   deny-default profile (tested 2026-12-17: `sandbox-exec` inside it fails with `sandbox_apply: Operation not
   permitted`, exit 71; inside an allow-default profile it works; the outer profile was built by hand from the same
   vendored base file, not by `macos.rs`). For a bot, the maintainer decided on 2026-12-17 that its Sandbox field
   may pick the agent's own sandbox instead of Codync's ([decided 9](#decided)); the two are never combined.
3. **Readable everywhere by default**, except hidden paths (Codync's data folder, credentials). Writable only where
   listed. A **lock list** stays read-only even inside writable roots, including paths that don't exist yet: what
   something trusted runs later, outside the sandbox (git hooks and config, agents' settings and hooks, editor tasks,
   shell rc files). Almost every published sandbox escape is one of those.
4. **Milliseconds, independent of folder size**: Seatbelt on macOS; on Linux bubblewrap wherever it can run (as Codex
   does), Landlock where it can't; on Windows Microsoft's MXC process container (tens of milliseconds, see
   [the measurements](../features/codync-sandbox.md#the-crate)). No copies or VMs.
5. **Fail closed**: a sandbox that can't be applied stops the turn with the reason; it never runs unsandboxed.
6. **No "run once outside the sandbox"** in v1. A bot that needs more gets another writable folder in its settings.
7. **Network**: the crate can turn it off (`Network::Off`), but the Bot setting has no switch in v1: turning it off
   would cut the agent from its own model API (Seatbelt can't filter by domain, Landlock only by TCP port). The
   Sandbox section says "network isn't limited yet"; the switch comes with a domain-allowlist proxy. Reference for
   it: Codex's managed SOCKS5 proxy and transparent TCP (`codex-rs/linux-sandbox`: a private network namespace whose
   connections a relay hands to an allowlisting proxy, with a DNS stub), not built now; the proposed design is
   [3b](#3b-network-allowlist), from [how Codex, Gemini CLI and Antigravity do it](codync-sandbox-upstream.md).
8. **Windows**: Microsoft's MXC `ProcessContainer` (`mxc-sdk`), modeled on Codex's `codex-rs/mxc-sandbox`, on
   Windows 11 24H2/25H2 with the August 2026 update or later (26H1 and 26H2 builds listed in MXC's
   `os-version-support.md`); older Windows stays `Unsupported` (the SDK's probe decides, not the build number).
   MXC's Required telemetry to Microsoft: decided off (the owner, 2026-12-13): `MXC_TELEMETRY_COMPONENT_PATH` is
   empty in `.cargo/config.toml`, so no build sends it (see [Windows](../features/codync-sandbox.md#windows)).
9. **One Sandbox field per bot: Off / Codync sandbox / the agent's own sandbox** (formerly open as D8). The last
   appears only for agents that have one (Claude Code, Codex, Gemini CLI, Antigravity). Every choice has one plain line
   beside it saying what it protects: Codync's holds the whole agent (its edit tools, MCP servers, and the network
   through the proxy), the same for every agent; an agent's own usually holds only its commands, and its edit tools
   follow its own permissions. The two can't be combined: an agent's own sandbox can't start inside Codync's
   deny-default Seatbelt (`sandbox_apply: Operation not permitted`, tested). This changes decided 2 (the agent's own
   sandbox is always off) for the "agent's own" choice. Claude Code's own sandbox wasn't part of the
   [study](codync-sandbox-upstream.md).
   - **The agent's own settings are the source of truth** for that choice: when the user's agent already has its
     sandbox on in its own settings (Claude Code's `sandbox.enabled`, Codex's sandbox mode, Gemini CLI's flag,
     environment or settings), Codync reads the agent's effective value (the logic lives in the `codync-agent`
     crate), shows "using <agent>'s own sandbox", and disables the Codync sandbox choice with a one-line reason (turn
     the agent's off first). Codync doesn't edit the agent's settings.
10. **Off by default** (formerly D6's default): the Codync sandbox is off by default for every bot and every thread,
    outside apps' and other outside sources' threads included ("統一我的 sandbox 不論是不是外部 app 都預設是關"). This
    reverses the earlier "on by default for outside sources" ([sandbox for outside sources](external-sandbox.md) says
    so; with it the user's own no-bot threads aren't sandboxed by default either). Plan threads and `/side` keep their
    read-only sandbox, which is built and isn't this setting (D11). Whether shipped #1036 stays is open (D9).
11. **On a network block, a card, not a bare 403** (formerly D2). The proxy holds the connection and asks, as Codex
    does: **Allow once / Allow for this conversation / Always allow** (adds the domain to the bot's allowlist)
    **/ Deny**. One card per domain at a time. No time limit, like every other card
    ([chat messages](../features/chat-messages.md)): Codync never counts down. If the program gives up on its own
    timeout (`npm`, `curl`), its connection just fails, the card stays, and pressing Always allow still adds the
    domain, so a retry passes. The card expires only when its turn ends, the user stops, or the host restarts. It is
    a question about Codync's own sandbox, answered by the user, never Codync answering an agent's permission for it.
    Files can't be held, so folder access stays with D4 (later a request card with the same look). Needs the proxy
    (3b). Not chosen: a 403 with a chat notice and "Add to allowlist", since the user is often away from the computer.
12. **Order**: 3a (the field, writable folders) before 3b (the network proxy). Reviewing outside pull requests without
    a VM is [parked](#parked): outside contributors' pull requests are now closed and the maintainer reimplements them.

## Open decisions

Proposals awaiting the maintainer, each with its options and the recommendation. D2 and D8 are now decided 11 and 9;
their numbers aren't reused.

### The Bot Sandbox

- **D1. Network choices.** Open. (A, recommended) Open / Allowlist / Model only: "Model only" is Codync's form of Codex's
  network off (the agent reaches its model, its commands reach nothing). (B) Open / Allowlist only, an empty list being
  "model only". (C) On / off as in Codex, the allowlist under advanced: "off" would misname "model only".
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
- **D6. The network when the sandbox is turned on.** Open. (A, recommended) It starts Open. (The default itself is
  decided: off, [decided 10](#decided).)
- **D7. Loopback in allowlist modes.** Open. The owner's 2026-12-14 call to keep loopback open (local models, local HTTP MCP
  servers) was for plan threads with the network open; an allowlist is the user's own tightening. (A, recommended)
  In Allowlist and Model only, loopback only to listed ports (suggest 11434 for Ollama, 1234 for LM Studio); Open
  keeps all of loopback. (B) All of loopback in every mode: nothing local breaks, but any local proxy bypasses the
  list.
- **D9. Does #1036 stay?** Open, for the maintainer. Shipped #1036 already runs an outside app's threads below Allow
  in the Codync sandbox by host policy, with no setting, and drops an Auto app thread to Ask where the sandbox can't
  run ([permissions](../architecture/permissions.md#a-threads-level)). Decided 10 was made without that in view, and
  reads two ways: (a) 3a removes #1036's host-policy sandboxing, and every thread follows the bot's field, off by
  default; (b) #1036 stays, and only the new per-bot field defaults off. Under (a), D10 becomes the remaining guard
  for outside sources. The outside page's earlier recommendation, made when the sandbox was to be on by default:
  keep #1036 as it is until part 3, which changes it to refuse where the sandbox can't run instead of dropping an Auto
  thread to Ask.
- **D10. An outside source that asks nothing needs a sandbox.** Proposed by the bot, awaiting the maintainer's OK: an
  outside source may be set to a level that asks nothing (Allow, [permissions](../architecture/permissions.md#levels))
  on a bot only if that bot has some sandbox on, Codync's or the agent's own; otherwise its level is capped below
  Allow, at a level that asks.
- **D11. Plan threads and `/side` on an agent's own sandbox.** Proposed: the agent's own sandbox first where
  verified, else Codync's. An agent's native mode qualifies only after it passes the `tools/agent-upstream` `plan`
  scenario (which makes the agent write and checks the write is blocked) in that mode; the list of qualifying agents
  lives in `codync-agent`, and a failure after an agent update falls back to Codync's sandbox. Until verified, plan
  threads and `/side` stay on Codync's sandbox, whose read-only guarantee they depend on today
  ([spike](#agents-own-sandbox-for-plan-threads)).

### Outside sources

The design these refer to is [sandbox for outside sources](external-sandbox.md). Recommendations in bold.

- **D12. The outside-sources choices** (Sandboxed / Not isolated / Off) and how they fit the one field (decided 9).
  Decided 10 turned the Codync sandbox off by default; that is not the outside page's **Off**, the gate that refuses
  outside sources, and which of the three choices the new default maps to is open (with D9). Also to settle with it,
  where the outside page and 3a disagree: the stored shape (`{outside, scope, writable}` there, the one field with
  `writable`, `network`, `domains`, `localPorts` in 3a) and the cap on writable folders (16 there, 32 in 3a). Earlier
  recommendation, made for a sandbox on by default: **all three**; Not isolated is the owner's "turn it off with the
  risk stated".
- **D13. Does Allow run sandboxed too**, where the sandbox is on? **Yes**: Allow on one bot isn't Allow on the whole
  computer.
- **D14. An unsupported computer**, where the user turned the sandbox on for outside sources: refuse, fall back to
  Ask, or let the user choose? **Refuse (the outside page's Off gate), with Not isolated offered**; Read still works. Cost: Windows service mode and agents like Hermes take no outside work.
- **D15. The user's own other computers** (network rule `allow`) too? **Yes, one rule.**
- **D16. An "also on this computer" choice?** **Yes, default outside only.**
- **D17. Can an outside turn write the bot's memory and instruction files?** **No, locked.**
- **D18. Can an app `thread_send` to a thread of this computer?** **No, until [trust domains](trust-domains.md#the-one-rule)
  deliver it under the app's level** (decided there on 2026-12-17, without a card).
- **D19. User-added hidden paths** (`.env`) in v1? **Not yet; with the network allowlist.**
- **D20. Unverified agents** (Cursor, custom commands)? **Allowed, marked unverified.**
- **D21. Where Not isolated or Off is set**: per bot, per app, or per app × bot? **Per bot** (waits for the owner):
  one setting where the agent runs; per app × bot would be a column on today's app → bot access rows, if asked later.
- **D22. Not isolated's disclosure**: how concrete, a second confirmation, a lasting "Not isolated" mark, lowering
  outside levels while chosen? **Concrete examples, a second confirmation, the lasting mark; no automatic lowering**
  (waits for the owner).
- **D23. Which sources**: app threads only, or also `message_bot` conversations, other computers and cloud
  assistants? **All outside sources; this computer stays out by default.**
- **D24. What the MCP API returns**: a boolean, or full / partial / off / unsupported with a reason? Paths? The tools
  it may use? Checkable before a call? In the tool descriptions? A warning when off? **The state with a reason, the
  level, no paths, no tool list (the level implies it), `bot_list` before a call, a line in the descriptions, a
  warning when Not isolated.**
- **D25. Where a no-bot thread's setting lives**: the computer (the no-bot box), a choice per thread, or the last
  thread's? **The computer**, the same field a bot has, shown in the computer's settings with a read-only line on
  the New thread page.
- **D26. An app's no-bot thread writes where?** **The folder the app gave (within its allowed folders), else its own
  folder.**
- **D27. Reading for outside threads**: the whole computer except hidden paths, or only the projects, the agent's
  files and system folders? **The whole computer in v1** (decided 3; toolchains read from many places), a stricter
  read choice later.
- **D28. Package caches**: private per sandbox, shared and writable, or shared and read only? **Private per
  sandbox**, the user's shared caches readable.
- **D29. The keychain and secret service**, reachable for the agent's own login? **Reachable, listed as a gap**:
  blocking it stops Claude Code from signing in on macOS.
- **D30. A blocked write**: a notice with a link to the settings, a card that adds the folder, or nothing? **A notice
  and a link** for outside text, never a card ([why](external-sandbox.md#when-something-is-blocked)); see D4 for a
  bot's own work.
- **D31. A private `TMPDIR` per thread?** **Yes**, `/tmp` still writable.
- **D32. Windows no-bot own folders**: move them out of the data folder (on every OS), or make them `Partial` on
  Windows? **Move them, on every OS.**
- **D33. Who may change a bot's sandbox**: only the user's clients, or also the `manage` tools and MCP apps? **Only
  the user's clients.**
- **D34. The network allowlist's defaults**, when it comes: the agent's API, registries the user turns on,
  `github.com`? **Yes**, plus the domains the user adds.

## 3a. The field and writable folders

The owner's ask: a per-bot setting that lets a bot work (Bypass included) while it can only change the folders it
was given.

`BotConfig.sandbox` (`{enabled, writable}`, `enabled` becoming the one field of [decided 9](#decided); off by default); `hello` carries the probe
(`sandbox: {support, reason}`). Bot settings on iOS, Android, desktop and the terminal get a Sandbox section: the
field, the writable folders (the bot's project and its own folder, listed and not removable; more can be added), one
line "Limits which files the bot can change; network isn't limited yet", and the probe's gaps or reason (the Codync
sandbox choice is disabled when unsupported). Threads inherit the bot's setting; plan threads are always read only.
The website's pictures and the manual follow.

Proposed design (from the 2026-12-17 [study](codync-sandbox-upstream.md), open where the open decisions say):

- **Setting**: `BotConfig.sandbox = {enabled, writable, network, domains, localPorts}` (`enabled` replaced by the one field; `network` an enum,
  `SandboxNetwork::{Full, Allowlist, ModelOnly}`, added in 3b, `Full` by default; `localPorts` the loopback ports
  allowed in the two narrow modes, such as a local model's). `hello.sandbox` adds `network: full | partial |
  unsupported` (an added field: no `minApp` raise, [compatibility](../reference/compatibility.md)).
- **Profile**: a `Profile::Bot`: writable are the project, the bot's folder, the thread's worktree, the folders the
  user added, temp, the agent's own state folders and the sandbox's npm cache; locked and hidden as for
  [outside apps' threads](../features/codync-sandbox.md#host-integration). Writable folders are absolute, have no `..`, are
  at most 32, and are never a drive root, the home folder itself or an agent's settings folder.
- **When it applies**: file rules are fixed when the agent starts, so a change restarts the agent before the next
  turn (the chat says so), read off the process (`Conn::sandboxed`) as for plan threads. Fail closed: a sandbox that
  can't start stops the turn with the reason.
- **MCP**: a new `GrantKind::Bot`: the bot's usual tools, except changing its own sandbox. A sandboxed managing bot
  stays boxed in (`manage.rs` `boxed_in`: it changes only sandboxed bots, the bots it creates are sandboxed, it can't
  pick their project). Its dev servers run in the same sandbox.
- **Agents it can't hold** (`footprint::sandbox_gap`: Hermes and the other agents whose tools run in a daemon outside):
  the Codync sandbox choice is disabled with the reason. Custom-command agents can turn it on, marked unverified.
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
  settings or the [network card](#3b-network-allowlist)'s Always allow), the card's answer (once, this
  conversation, always, deny, expired; never the domain).

## 3b. Network allowlist

**Why the network is different for Codync.** Codex and Antigravity sandbox each command and keep the agent, with its
model traffic, outside: turning a command's network off costs them nothing. Codync holds the whole agent tree, as
Gemini CLI's classic sandbox does: its model traffic is inside, and so are Codync's MCP servers, which call the host
over loopback HTTP (`host/src/mcp.rs`, `host_call`). `Network::Off` would cut both. So a Bot's network can only be
open, an allowlist, or the model only, through a proxy that always lets the agent's model domains and the host's port
through. Codync can't sandbox per command instead: the agent runs its own tools, and Codync never sees a command
before it runs. In exchange the sandbox covers what per-command sandboxes leave out (the agent's edit tools, MCP
servers, its own connections), the same for every agent.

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

- **On a block** ([decided 11](#decided)): the proxy holds the connection and the chat shows a
  card, as Codex does: "Bot X wants to reach registry.npmjs.org" with Allow once / Allow for this conversation /
  Always allow (adds the domain to the bot's allowlist) / Deny. Recorded even when the command itself succeeds.
- **The proxy stops**: a bot on an allowlist stops its turn with the reason; it never runs on with the rules but no
  proxy.
- **What it doesn't stop**: the allowlist limits where connections go, not what they carry. With `github.com` listed
  and the user's git credentials in reach (the keychain stays readable, [sandbox](../features/codync-sandbox.md#host-integration)),
  an agent can still push. Name lookups can carry data out on macOS. The manual says so; Codex's GET-only `limited`
  mode needs TLS interception and isn't proposed.
- Order: macOS, then bubblewrap, then Windows.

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

### Before 3b

Unverified.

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

## Parked

### Reviewing outside pull requests without a VM

Parked on 2026-12-17 (decided 12); kept as it was.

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
