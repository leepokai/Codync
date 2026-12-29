---
description: Read when code, a page or a pull request names a decision of the sandbox by number ("decided 6"), or before you go against one.
---

# Codync sandbox: decided, 1 to 15

The full text of the numbered decisions of [the plan](../codync-sandbox.md#decided). "Decided 6" is this list; "D6" is the [open decisions](open-decisions.md). Numbers aren't reused.

Items 1 to 8 are the principles the built sandbox follows (2026-12-13), 9 to 12 the decisions of 2026-12-17, and 13 to
15 those of 2026-12-20.

1. **The OS sandbox is the guarantee; an agent's mode is only the experience.** Every agent runs in its normal mode
   (the bot's permission profile) inside the sandbox, and Codync answers none of its requests for it. Plan threads
   stop using agents' read-only modes: that also fixes Antigravity plan threads, whose `plan` mode
   (antigravity-acp 1.5.28) blocks MCP tools, so `save_plan` failed.
2. **The whole agent process tree is inside** (adapter, CLI, its shell, its stdio MCP servers), not only its shell
   as Claude Code's own sandbox does. The agent's own sandbox is turned off: Seatbelt can't nest inside a
   deny-default profile (tested 2026-12-17: `sandbox-exec` inside it fails with `sandbox_apply: Operation not
   permitted`, exit 71; inside an allow-default profile it works; the outer profile was built by hand from the same
   vendored base file, not by `macos.rs`). Since 2026-12-17 a bot's Sandbox field
   may pick the agent's own sandbox instead of Codync's (decided 9); the two are never combined.
3. **Readable everywhere by default**, except hidden paths (Codync's data folder, credentials). Writable only where
   listed. A **lock list** stays read-only even inside writable roots, including paths that don't exist yet: what
   something trusted runs later, outside the sandbox (git hooks and config, agents' settings and hooks, editor tasks,
   shell rc files). Almost every published sandbox escape is one of those.
4. **Milliseconds, independent of folder size**: Seatbelt on macOS; on Linux bubblewrap wherever it can run (as Codex
   does), Landlock where it can't; on Windows Microsoft's MXC process container (tens of milliseconds, see
   [the measurements](../../features/codync-sandbox.md#the-crate)). No copies or VMs.
5. **Fail closed**: a sandbox that can't be applied stops the turn with the reason; it never runs unsandboxed.
6. **No "run once outside the sandbox"** in v1. A bot that needs more gets another writable folder in its settings.
7. **Network**: the crate can turn it off (`Network::Off`), but the Bot setting has no switch in v1: turning it off
   would cut the agent from its own model API (Seatbelt can't filter by domain, Landlock only by TCP port). The
   Sandbox section says "network isn't limited yet"; the switch comes with a domain-allowlist proxy. Reference for
   it: Codex's managed SOCKS5 proxy and transparent TCP (`codex-rs/linux-sandbox`: a private network namespace whose
   connections a relay hands to an allowlisting proxy, with a DNS stub), not built.
   **Replaced on 2026-12-20** by [3b](../codync-sandbox.md#3b-network-allowlist): the setting has a network choice, held
   by a proxy, from [how Codex, Gemini CLI and Antigravity do it](upstream.md).
8. **Windows**: Microsoft's MXC `ProcessContainer` (`mxc-sdk`), modeled on Codex's `codex-rs/mxc-sandbox`, on
   Windows 11 24H2/25H2 with the August 2026 update or later (26H1 and 26H2 builds listed in MXC's
   `os-version-support.md`); older Windows stays `Unsupported` (the SDK's probe decides, not the build number).
   MXC's Required telemetry to Microsoft: decided off (2026-12-13): `MXC_TELEMETRY_COMPONENT_PATH` is
   empty in `.cargo/config.toml`, so no build sends it (see [Windows](../../features/codync-sandbox.md#windows)).
9. **One Sandbox field per bot: Off / Codync sandbox / the agent's own sandbox** (formerly open as D8). The last
   appears only for agents that have one (Claude Code, Codex, Gemini CLI, Antigravity). Every choice has one plain line
   beside it saying what it protects: Codync's holds the whole agent (its edit tools, MCP servers, and the network
   through the proxy), the same for every agent; an agent's own usually holds only its commands, and its edit tools
   follow its own permissions. The two can't be combined: an agent's own sandbox can't start inside Codync's
   deny-default Seatbelt (`sandbox_apply: Operation not permitted`, tested). This changes decided 2 (the agent's own
   sandbox is always off) for the "agent's own" choice. Claude Code's own sandbox wasn't part of the
   [study](upstream.md).
   - **The agent's own settings are the source of truth** for that choice: when the user's agent already has its
     sandbox on in its own settings (Claude Code's `sandbox.enabled`, Codex's sandbox mode, Gemini CLI's flag,
     environment or settings), Codync reads the agent's effective value (the logic lives in the `codync-agent`
     crate), shows "using <agent>'s own sandbox", and disables the Codync sandbox choice with a one-line reason (turn
     the agent's off first). Codync doesn't edit the agent's settings.
10. **Off by default** (formerly D6's default): the Codync sandbox is off by default for every bot and every thread,
    outside apps' and other outside sources' threads included. This
    reverses the earlier "on by default for outside sources" ([sandbox for outside sources](outside-sources.md) says
    so; with it the user's own no-bot threads aren't sandboxed by default either). Plan threads and `/side` keep their
    read-only sandbox, which is built and isn't this setting (D11). Outside apps' threads below Allow are the
    exception since 2026-12-20 (decided 13).
11. **On a network block, a card, not a bare 403** (formerly D2). The proxy holds the connection and asks, as Codex
    does: **Allow once / Allow for this conversation / Always allow** (adds the domain to the bot's allowlist)
    **/ Deny**. One card per domain at a time. No time limit, like every other card
    ([chat messages](../../features/chat-messages.md)): Codync never counts down. If the program gives up on its own
    timeout (`npm`, `curl`), its connection just fails, the card stays, and pressing Always allow still adds the
    domain, so a retry passes. The card expires only when its turn ends, the user stops, or the host restarts. It is
    a question about Codync's own sandbox, answered by the user, never Codync answering an agent's permission for it.
    Files can't be held, so folder access stays with D4 (later a request card with the same look). Needs the proxy
    (3b). Not chosen: a 403 with a chat notice and "Add to allowlist", since the user is often away from the computer.
12. **Order**: 3a (the field, writable folders) before 3b (the network proxy). Reviewing outside pull requests without
    a VM is [parked](../codync-sandbox.md#reviewing-outside-pull-requests-without-a-vm): outside contributors' pull requests are now closed and the maintainer reimplements them.
13. **#1036 stays, as a setting that is on by default** (2026-12-20, formerly open as D9): an outside app's thread below
    Allow runs isolated in Codync's sandbox unless the user turns that off for the bot. It is a switch of its own in
    the bot's Sandbox section, apart from the bot's field. Off, the thread runs at the app's level outside the sandbox
    (Auto is Auto; Ask still asks before each action) and keeps only its own token, with no working connectors; turning it
    off names the risk, asks a second time and leaves a *Not isolated* mark in the settings. On where the computer or
    the agent can't be held: as before, Auto asks before each action, and the section says why. While Codync's sandbox
    holds the bot itself, the switch is locked on.
14. **An agent whose own sandbox is on can't be put in Codync's** (2026-12-20): the choice is disabled with what to turn
    off first. For Codex that means Codync's can be chosen only where its effective setting is full access.
15. **The agent's own sandbox wins** (2026-12-20): when the user turns it on after choosing Codync's, the bot moves to
    the agent's own before its next turn, and its chat says so and that the agent's own usually holds only the
    commands it runs. Turned off again, the bot is back in Codync's: the choice is kept all along. Settings Codync
    can't read never leave the bot with no sandbox: it stays in Codync's. The switch of 13 doesn't follow the agent's
    own sandbox.
