---
description: Read when you need to know which part of Codync owns something, how the parts talk, or where a new piece of logic belongs.
---

# Architecture

Codync keeps agents and their working files on a computer. Clients address that computer's bots; the host owns execution, transcripts and authorization.

Prefer [independent Rust crates](rust-crates.md) for cohesive, separable features. Keep dependencies one-way and test each library without the host.

## Contents

- [Runtime paths](#runtime-paths)
- [Ownership and storage](#ownership-and-storage)
- [Host owns the logic](#host-owns-the-logic)
- [Guide agents, don't fence them](#guide-agents-dont-fence-them)
- [Agent handoffs](#agent-handoffs)
- [Host execution](#host-execution)
- [Client state and routing](#client-state-and-routing)
- [Service boundaries](#service-boundaries)
- [Release and environment boundaries](#release-and-environment-boundaries)
- [Subsystems at a glance](#subsystems-at-a-glance)

## Runtime paths

```mermaid
flowchart LR
    Phone[iPhone] -->|Encrypted WebSocket| Cloud[cloud/ Cloudflare Worker + ComputerRelay DO]
    Phone -->|Encrypted direct channel| Host[codync-host]
    Cloud <-->|Encrypted frames| Host
    Local[Desktop app / TUI] -->|Loopback HTTP + SSE| Host
    SSH[Desktop SSH tunnel] -->|Forwarded loopback HTTP + SSE| Host
    Host -->|ACP over stdio| Agents[Coding agents]
    Host --> DB[(Local SQLite)]
    Host -->|Sealed alert| Push[relay/ APNs Cloudflare Worker]
    Push --> APNs[Apple Push Notification service]
    APNs --> Phone
```

The phone tries direct candidates first, with a 1.5-second connection race, then uses the configured cloud relay. Both paths use the same end-to-end encrypted channel. Tailscale is an optional direct route. Loopback bearer credentials are for local applications and SSH forwarding, not phone pairing.

## Ownership and storage

| Data | Owner and location |
|---|---|
| Bots, chats, replies, revisions, authorized devices | Host SQLite in its data directory (`~/.codync` by default; `CODYNC_HOME` overrides it) |
| Host signing and mailbox keys | `identity.json`, separate from SQLite |
| Loopback API bearer token | Host `token` file |
| Agent context and provider credentials | Coding harness on that computer |
| Long-term bot memory | Host SQLite `memory_*` tables (`codync-mem`) |
| Account users, computer ownership, devices and grants | `cloud/` D1 |
| Presence, host-signed ACL, offline encrypted mailbox | Per-computer `ComputerRelay` Durable Object |
| Phone remote-device signing and push keys | Keychain, partitioned by account context |
| Desktop account token and cloud device key | App data, sealed with Electron `safeStorage`; not kept without OS encryption ([accounts](../guides/accounts-and-ssh.md)) |
| Client mirror, widget snapshots, selected computer | Per-account cache/App Group storage |
| APNs signing key and ticket encryption key | `relay/` Cloudflare Worker secrets |

Cloud account metadata includes names, public keys, ownership and access state. Chat/channel contents and notification title/body are encrypted. Routing IDs, timing and sizes remain visible to the relevant service; “end-to-end encrypted” does not mean all metadata is hidden.

## Host owns the logic

Product logic and heavy work run once, in the Rust host. The iPhone app, the desktop app and the terminal UI are views over host state: logic in one client would need a copy in the others, and the copies drift.

The host owns:

- Bots, chats, sessions and agent processes: creating, configuring, starting, idling and resuming them.
- MCP servers and connectors: installing them, parsing pasted configs, sign-in, and handing them to agents.
- Conversation rules: groups, replies, mentions, collaboration and queueing.
- Routines, memory, usage, bot order, voice-call credentials, remote screen signaling and push sealing.
- Validation, state every client shows the same way, and anything that spawns processes or touches the computer's files.

Clients keep:

- Rendering, input and animation; UI-only state (drafts, scroll position, selection, open sheets); optimistic display that host events then confirm or replace.
- Work only the device can do. On iPhone: microphone and speech, Keychain, APNs registration, push decryption in the notification extension, end-to-end channel crypto and widgets. In the desktop main process: installing and controlling the host service, SSH tunnels, the speech helper, Codync Screen registration and app updates.

When a client needs data or behavior the host doesn't offer, add a host method or event (additive; see [compatibility](../reference/compatibility.md)) and use it from every client. Never rebuild it inside one client.

## Guide agents, don't fence them

Codync follows [The Bitter Lesson](http://www.incompleteideas.net/IncIdeas/BitterLesson.html): methods that lean on growing model capability win over hand-built human knowledge, and every model release makes rigid rules more of an obstacle than a help. So what Codync wants from an agent (when to reply, how to hand work over, how to end a bot-to-bot exchange, what to remember) reaches it as guidance in the prompt (`host/src/prompt`), and the agent decides.

- Don't add hard limits on agent behavior: round or turn caps, forced workflows, steps the host runs in the agent's place, or blocks on what it may say or try. Describe the goal and the reason, and let the model apply it.
- Hard checks stay only for safety boundaries: permission levels and approvals, data isolation between chats, computers and accounts, and security (input validation, the keeper, cloud agents without sudo and sandboxes). A user's own setting (a limit they chose) is theirs to set, not a default Codync imposes.
- The harness and model decide how to handle misleading instructions in web pages, issues and packages. Codync adds no separate content filter. The [checks for external issues and pull requests](../guides/issue-pr-review.md) still apply.
- When an agent keeps getting something wrong, improve the guidance first; a hard rule needs a safety reason.

## Agent handoffs

Put [progressive disclosure](../README.md#progressive-disclosure) first when designing context for both automatic fallback and manual switches. Start with what the receiving session already knows. Include any missing goal, active constraints and unfinished work before pointing to background records.

For example, if the connection dropped while opening a pull request, keep the unknown outcome and the branch name in the handoff so the agent can check for an existing PR before retrying. Link to the original attempt for troubleshooting.

For what the host sends today, see [carrying the turn over](../features/agent-fallback.md#carrying-the-turn-over).

## Host execution

`api/` and `remote/channel.rs` share dispatch and caller checks. `hub.rs` coordinates actors and event publication; `store/` persists mutations and the global revision. Clients catch up from `rev`, then follow events. Duplicate sends are identified by `clientNonce`.
An event that carries a bot is built whole (`hub/sync.rs`) under `Hub::emit_lock`, several times a second for a busy
bot, so what it reads comes from an index (`Store::open`), never from a scan of a chat or of every bot's threads:
while it reads, every other bot and API call waits.

A relay link whose channel is busy (still sending a long catch-up) waits for room instead of closing; only one that stays unread for `LINK_STALL` closes (4008), and the device reconnects from its cursor.

`agent/bot/` serializes each bot's turns and owns its ACP process. Its chat turns use its main session. Work away from the chat runs in threads, each a bot row with its own actor, agent process and session: the threads that take the tasks of the bot's event box (its own work, routine runs, other bots' requests, threads the user or an outside app starts; `chat/work/`), and the bot's chat in each group it is in, another chat of the bot's with its own chat's tools (`chat/group/chats.rs`); the group itself has no harness. How these fit together: [bots, threads and work](conversation-runtime.md#bots-threads-and-work). An agent running when the host stops, mid-turn or idle with work in the background, goes on in the same process, which a shim keeps ([agents that outlive a host restart](agent-shim.md)). See [groups and replies](../features/groups-and-replies.md), [collaboration](../features/bot-collaboration.md) and [context/memory](../features/context-and-memory.md).

## Client state and routing

- On iPhone, `AccountSession` owns Clerk integration; `AccountStore` owns one account context's computer stores.
- `BotReference(accountId, computerId, botId)` identifies a destination. Widgets and pushes carry account/computer scope.
- `BotStore` mirrors one computer and consumes a `HostTransport`: loopback or encrypted channel.
- Account changes retire the old stores (iOS waits there for their queued disk writes, `BackgroundWrite.flush`); late responses must not update the new context. Signing out keeps that context (its key, computers and caches) and only stops its alerts; Start over and Delete account erase it.
- The desktop app (`apps/desktop/`) has its own TypeScript `BotStore` and attaches its local host and configured SSH hosts through loopback only ([desktop app](desktop-app.md)). iPhone connections use device identities.

Several computers per account are supported: the iPhone and Android apps pair several, with a heading per computer in the roster, Computer management for each, and each computer's push, usage and widgets; the desktop app attaches its local host and configured SSH hosts. Account-scoped aggregation and SSH build on the same structure (`AccountStore`, `BotReference`).

## Service boundaries

Who may reach a computer and how (sign-in, accounts, pairing, managing over SSH, and the names of each state): [connections and accounts](connections.md).

`cloud/` implements `/v1`, Clerk authentication, computer registration/claim, host-approved access, WebSocket relay and mailbox. `relay/` implements APNs registration tickets and push forwarding. [Remote protocol](../reference/remote-relay.md) defines wire details; [Cloudflare testing](../guides/cloudflare-testing.md) distinguishes these paths during acceptance.

Remote screen uses the channel for signaling and WebRTC for media/input. Cloudflare Realtime TURN forwards encrypted media/input when a cloud connection cannot establish a direct WebRTC path. [Remote screen](../features/remote-screen.md) describes the helpers and current limitations.

## Release and environment boundaries

Client/host compatibility uses mutual minimum versions (`minApp` / `minHost`, see [compatibility](../reference/compatibility.md)). The channel wire version (`v=1`), pairing URL version (`v=3`) and the cloud health endpoint's service version are separate values.

The `iOS Dev` scheme (`DevDebug` / `DevRelease`) uses `apps/shared/Config/dev.plist`; `iOS` (`Debug` / `Release`) uses `main.plist`. The desktop app takes the same values through `apps/desktop/tools/account-config.mjs`. The host compiles in its cloud from `CODYNC_ENV` (`main`, else dev), set by the same packaging script (`dist:<platform>:dev` / `dist:<platform>:main`). See [environments](../guides/environments-and-deployment.md).

## Subsystems at a glance

The reference detail the agent instructions ([AGENTS.md](../../AGENTS.md)) point to; each line links the page that owns it.

- **Agents**: the `codync-agent` crate detects installed harnesses (`crates/agent/src/backends.rs`: login-shell PATH + known dirs) and the ACP registry (`crates/agent/src/registry.rs`, cached in `~/.codync/registry.json`, binaries under `~/.codync/agents`), drives agents over ACP (JSON-RPC on stdio, hand-rolled in `crates/agent/src/acp.rs`) or Codync's own [native adapters](native-adapters.md), and gives back requests that answer themselves when dropped. One actor per bot (`agent/bot/`) builds transcript entries from its typed events.
- **API**: `POST /api/<method>` + SSE with the bearer token (`~/.codync/token`) is for its own user's programs on this computer only (desktop app, SSH tunnel, local helpers: [on one computer](connections/on-one-computer.md)); phones and other remote clients use the E2E channel (`/channel` direct, or the Cloudflare relay). Default port 19222.
- **Remote access** (Cloudflare relay primary, direct LAN/Tailscale alternative, accounts, SSH, public routine webhooks queued in the relay §7.8, the cloud assistant MCP connector at mcp.codync.dev §7.9): [remote relay](../reference/remote-relay.md).
- **Remote screen** (`host/src/screen/` is the reference): phones and the desktop app (`views/screen/`, other computers only) view/control a computer over WebRTC (hardware H.264, negotiated trickle ICE with complete-SDP fallback, signaled through `screenPrepare` / `screenOffer` and `screenCandidate` / `screenCandidates`, input on data channels `input` / `input-fast`); bots get the built-in `computer` MCP server (`codync-host mcp computer`, `host/src/mcp.rs`) when their `computer` flag is on; its tools run on the bundled cua-driver, which Codync Screen starts on macOS so its grants apply, or on GNOME and KDE through the desktop's sharing session in `codync-screen` (both in the `codync-computer` crate); Remote screen's switch stops bots only on macOS ([computer use](../features/computer-use.md)). Capture/input live in a helper on `~/.codync/screen.sock`: `apps/screen-macos` (macOS, launchd agent the desktop app registers via `SMAppService`, owns the TCC grants) or `apps/screen-linux` (`codync-screen`: portals, or a plain X display on `$DISPLAY`, + GStreamer, started by the host). On by default (Linux: only with a graphical session); `setScreenEnabled` is accepted only from loopback. An interactive viewer takes over (bots may only look).
- **Push**: iOS registers its APNs token with `relay/` → gets an AES-GCM ticket → gives it (plus its X-Wing push key) to the host; the host seals title/body to that key and a Notification Service Extension opens it, so `relay/` sees only generic text. Alert kinds: *needs you*, *done*, and *failed*, suppressed while the iOS app is connected: [notification design](../design/push-and-live-activity.md).
- **Voice call** (iPhone, desktop): [on-device speech](../features/on-device-speech.md) (Apple's recognizers; on the Mac in the `codync-speech` helper), or OpenAI / Gemini realtime on the user's own key (kept in the host's vault, which mints per-call credentials; audio goes device ↔ provider); the host sees plain messages. Grok-style call bar: [voice call](../features/voice-call.md).
- **Usage**: read from the agents on the computer, for the agents a bot runs or the user turned on; a choice per computer on the host: [usage limits](../features/usage-limits.md).
- **Desktop app**: thin. The Mac build bundles `codync-host` in `Contents/Resources` (Linux uses the installed host) and installs it as a launchd/systemd agent via `codync-host install`; the menu bar/tray shows status/pairing/usage and opens the chat window. Not sandboxed, not Mac App Store (the host must spawn CLIs): [desktop app](desktop-app.md).
