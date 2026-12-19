# File structure and naming

This is the map of the current repository. Paths below are repository-relative. Start with the [architecture overview](overview.md) for runtime relationships.

## Top-level layout

```text
Codync/
├── host/                      # Rust daemon and terminal client
│   ├── src/
│   │   ├── main.rs            # CLI entry, shared helpers (LockExt, http)
│   │   ├── *_cli.rs           # Subcommands with their own module: cloud, network (+ network_cli/setup.rs: `network setup`), send (+ send_cli/: event feed, --wait)
│   │   ├── hub.rs, store/     # Shared state + event fan-out / SQLite persistence (schema, model, bots, entries, devices)
│   │   ├── service/           # Data dir, launchd/systemd/Windows install, keep-awake
│   │   ├── usage/, mcp.rs     # usage/: which agents' plan limits are read and shown (readers: crates/agent/src/usage/); mcp.rs: built-in stdio MCP servers; mcp/remote.rs: remote connector proxy; mcp/local.rs: a local connector's command, with the no-tools fallback
│   │   ├── screen/            # Remote screen: helper protocol, helper socket, viewers (phones, desktop app), bot computer use (cua-driver)
│   │   ├── api/               # Dispatch (mod.rs), HTTP/SSE routes (http.rs, events.rs), method groups (bots.rs, host.rs, marketplace.rs, remote.rs), caller permissions (devices.rs)
│   │   ├── agent/             # ACP client, harness discovery, registry, sign-in, setup PTYs, bot actor, new bot defaults (new_bot.rs), MCP servers a chat goes without told in it (server_notice.rs)
│   │   ├── chat/              # Groups, bot-to-bot requests, prompt snapshots, memory
│   │   ├── remote/            # Identity, wire crypto, E2E channel, cloud, relay socket, push
│   │   ├── market/            # Marketplace (registry.rs, install.rs, skills.rs; runtime.rs: is a connector's command here; unavailable.rs: a connector a chat goes without), Composio, MCP OAuth
│   │   └── tui/               # Terminal client (app/: state and input, the bot form in forms.rs + approvals.rs, the group form in group_form.rs; view/: drawing; manage/ + sheets.rs: settings; connections.rs: secure connection requests)
│   └── tests/                 # Host integration tests and scripted ACP agents
├── apps/
│   ├── project.yml            # XcodeGen source of truth for every Apple target
│   ├── Codync.xcodeproj/      # Generated Xcode project
│   ├── shared/Config/         # {dev,main}.plist: environment for the iPhone, Android and desktop apps
│   ├── ios/                   # App/, Views/, Resources/, Widgets/, NotificationService/, Share/ (share sheet), WhatsNew.md (App Store notes)
│   │   └── Kit/               # The iPhone app's Swift package
│   │       ├── Sources/
│   │       │   ├── CodyncKit/  # Wire models, transports, design; widget-safe
│   │       │   │   ├── Client/
│   │       │   │   ├── Models/
│   │       │   │   ├── Design/
│   │       │   │   └── Resources/
│   │       │   └── CodyncUI/   # Stores, screens and custom controls
│   │       │       ├── Store/
│   │       │       ├── Bots/
│   │       │       ├── Thread/
│   │       │       ├── Call/
│   │       │       ├── Screen/
│   │       │       ├── Marketplace/
│   │       │       ├── Routines/
│   │       │       ├── Usage/
│   │       │       └── Resources/
│   │       └── Tests/         # CodyncKitTests and CodyncUITests
│   ├── desktop/               # Electron app for macOS, Linux and Windows (see desktop-app.md)
│   │   ├── src/main/          # Host service, tray, account, updates, SSH, screen, speech
│   │   ├── src/preload/       # window.codync bridge
│   │   ├── src/renderer/      # React UI: store/, components/, views/
│   │   └── native/            # codync-speech (macOS on-device speech helper)
│   ├── android/               # Android phone app (Kotlin, Compose), ported from the iPhone app; WhatsNew.md (Google Play notes)
│   │   ├── core/              # JVM models, crypto, pairing, encrypted channel, host and cloud clients
│   │   ├── design/            # Codync's components: palette, type, motion, glass, sheets, menus, dialogs, controls, symbols
│   │   ├── app/               # Screens, the stores (AccountStore, one AppStore per computer), notifications, Live updates, Glance widgets
│   │   └── tools/             # symbols.py (SF Symbol stand-ins), launcher_icon.py, agent_icons.py
│   ├── screen-macos/          # macOS screen helper (Xcode Screen target)
│   ├── screen-macos-tests/    # Swift package testing the helper's socket lifecycle, candidate rules and protocol
│   └── screen-linux/          # Linux screen helper: portals or a plain X display, GStreamer
├── cloud/                     # Account API + encrypted relay Cloudflare Worker and Durable Object
│   ├── src/
│   ├── migrations/            # D1 migrations
│   └── test/                  # workerd tests; e2e/ runs against a real test host
├── private-relay/             # Single-process relay (the cloud WebSocket subset) for a person's own computers
├── relay/                     # Separate APNs push Cloudflare Worker; src/ and test/
├── discord/                   # Discord GitHub-role Cloudflare Worker (discord.codync.dev)
├── docs/                      # Architecture, features, design, guides, reference, upstream agent bugs, plans, investigations, archive
├── tools/                     # Release, App Store and Google Play submission (store_release.py: what both share), font scripts, xcodebuild.sh (shared compile cache), install-dev.sh (Codync Dev on this Mac, the iPhone and the Mac mini), ios-ota.sh (publishes the iOS Dev build for over-the-air install over the tailnet; called by install-dev.sh), after-code-change/ (the after-code-change tier plan), stop-port.mjs (stop by port, never `pkill -f`), hooks/ (Claude Code hooks: bash-guard.mjs, edit-guard.mjs), repo-lint.mjs (rules no language linter reaches), check-swift-pins.py (the Swift package pins Dependabot can't read, [dependency updates](../guides/dependency-updates.md#swift-packages-in-appsprojectyml)), security-scan.py (the security scanners on a pull request's changes, [security check](../guides/security-check.md#tools)), semgrep/ (Codync's own Semgrep rules and their test fixtures, [new capabilities](../guides/security-check.md#new-capabilities)), post-comment.py (posts a comment to an issue's or pull request's author once, [comments to authors](../guides/issue-pr-review.md#comments-to-authors)) and commit-msg.mjs (the commit message check, and the pull request title check `pr-validation.py` and `pr-gate.py` run), seed-worktree.py (clones build folders into a new worktree from `.githooks/post-checkout`; what it clones: the root `.worktreeinclude`, [build cache](../guides/build-cache.md))
├── packaging/                 # Distribution templates
├── marketing/app-store-screenshots/ # App Store screenshot editor (bun dev; Export bundle → out/)
├── web/                       # Website (Next.js static export)
└── .github/workflows/         # CI, signing and release automation
```

`build/`, `apps/ios/Kit/.build/`, `apps/desktop/out/`, `apps/desktop/dist/`, Cargo `target/`, `node_modules/` and Wrangler local state are generated working data. They are not source modules and should not become documentation locations. Edit `apps/project.yml` and run `xcodegen generate --spec apps/project.yml`; never hand-edit `project.pbxproj` (`tools/bump-version.py` sets its `MARKETING_VERSION` lines to what xcodegen would write).

## Targets

- `apps/desktop/` — desktop app for macOS, Linux and Windows (Electron; `npm run dev`, packaged by `.github/workflows/release-desktop.yml`)
- `iOS` (`apps/ios/`) — iOS app
- `Screen` (`apps/screen-macos/`) — Codync Screen: capture, input and WebRTC for Remote screen, embedded in the macOS desktop app (`Contents/Library/LoginItems`); starts the computer-use driver it carries in `Contents/Helpers`
- `apps/screen-macos-tests/` — native helper tests: socket lifecycle, candidate rules and the protocol it shares with the host (`swift test --package-path apps/screen-macos-tests --scratch-path build/dd/screen-macos-tests`)
- `apps/screen-linux/` — `codync-screen` (Rust, GStreamer + xdg portals, or `ximagesrc` + XTest on a plain X display: `control/`, `x11/`; viewers in `viewer/`), the Linux Remote screen helper
- `Widgets` (`apps/ios/Widgets/`) — usage widget + bot Live Activity (bundle id `com.pokai.Codync.ios.LiveActivity`)
- `apps/android/` — Android app (`com.pokai.Codync.android`, Dev `.dev`; Gradle modules `app`, `core`, `design`; CI `.github/workflows/android.yml`)
- `CodyncKit` (`apps/ios/Kit/`) — the iPhone app's Swift package: `CodyncKit` + `CodyncUI` libraries (tests: `../../../tools/xcodebuild.sh test -scheme CodyncKit-Package` from `apps/ios/Kit` on an iOS simulator)

## Where to make a change

| Responsibility | Source entry points |
|---|---|
| CLI and background service | `host/src/main.rs`, `service/`, `watchdog.rs` (a host that stops answering is restarted), `logging.rs` (the default log filter and `host.log` rotation, [logging](../guides/logging.md)); subcommands `cloud_cli.rs` (`ask.rs` reads a secret or a yes or no for them), `network_cli.rs` (+ `network_cli/setup.rs`, `setup/hooks.rs`: `network setup` writes the MCP server and hooks into each coding agent's config), `send_cli.rs` (+ `send_cli/events.rs`, `wait.rs`) |
| API, caller permissions, event ordering | `host/src/api/`, `hub.rs` |
| Workflows (a graph on this computer, separate from a bot's routines) | `host/src/workflows/`; desktop `apps/desktop/src/renderer/views/workflows/`; iPhone `apps/ios/Kit/Sources/CodyncUI/Workflows/`; Android `apps/android/app/` workflow screens; terminal `host/src/tui/manage/workflows.rs`, `view/workflows.rs` |
| SQLite transcript, bots, lanes and sessions | `host/src/store/` (`entries.rs`, `bots.rs`, `model.rs`, `devices.rs`, `schema.rs`) |
| Agent process, ACP, queue and session lifecycle | `host/src/agent/bot/` (`adopt.rs` a turn taken over from the last host, `launch.rs`, `queue.rs`, `session.rs`, `steer.rs`, `turn.rs`, `updates.rs`; how Codex and pi get Codync's MCP servers is `host/crates/agent/src/mcp_names.rs` and `pi.rs`), `acp.rs` (+ `acp/codebuddy.rs`, CodeBuddy's ACP extensions), `process.rs` (process-tree ownership; `process_unix.rs` on macOS and Linux, `process_windows.rs` on Windows); `host/src/agent/shim.rs` how bots' agents start under shims (+ `shim/kept.rs` the turns left to them as the host stopped; [agents that outlive a host restart](agent-shim.md)) |
| Compaction timing and rollover | `host/src/agent/bot/compaction.rs`, the handoff card in `host/src/chat/handoff.rs`; the rules in `codync-mem`'s `compaction.rs` |
| Group room turns / bot-to-bot requests and two bots' conversations (`team/conversation.rs`) | `host/src/chat/group.rs` (+ `group/rooms.rs`, members' chats in the group `group/chats.rs`, speaking up by itself `group/speak.rs`, task lines `group/work.rs`) / `team.rs` |
| Work: tasks, threads and the event box (the dispatcher, steering, a thread's transcript) | `host/src/chat/work/` (`mod.rs` a thread's turn end, the report, host start; `tasks.rs` the box and its wire shape; `dispatch.rs`; `steer.rs`; `tools.rs`; `recall.rs` `recall_task`; `prompts.rs`; `sources.rs` routine runs and bot requests as tasks; `thread.rs` the user's messages to a task's thread; `tell.rs` the bot's chat passing words on to a thread (`tell_thread`, going on in an ended task's session); `sweep.rs` the hourly look; `watch.rs` the watchdog for a thread that looks stuck; `reply.rs` the answer to `tell_thread`'s `reply`; `ask_chat.rs` a thread's `ask_chat` and the bot's `answer_thread`; `peer.rs` a thread's own `tell_thread` and `work_status`, to its bot's other threads; `overlap.rs` telling a thread its changes would conflict with another's, found in the watchdog's look; `plain.rs` threads without a bot and their own folders; `archive.rs` older threads: tasks out of the box, parked thread bots, `threadKeepDays` and `olderThreads`, stored in `host/src/store/archive.rs`; `worktree.rs` a thread's git worktree, git itself through `host/src/git.rs`, `fill.rs` what a new worktree is given, and `pull.rs` a thread's pull request, looked up with `gh`; `thread_model.rs` the model a thread runs on; `context_use.rs` how full a thread's context is (`work[].context`); `plan_ring.rs` a thread's header ring (`work[].plan`, the window picked in `host/src/usage/ring.rs`); `rename.rs` `renameWork`; `external.rs` threads an outside app starts over MCP), a thread's background work in `host/src/agent/bot/background_work.rs` and `background_tasks.rs`, the computer lock the chat and its threads share in `host/src/screen/lock.rs`; how it fits together: [bots, threads and work](conversation-runtime.md#bots-threads-and-work); desktop `apps/desktop/src/shared/work.ts`, `threads.ts`, `src/renderer/store/older-threads.ts` (older threads paged for the Threads list, and the Delete old threads choices), `src/renderer/views/chat/WorkCapsule.tsx`, `WorkTimeline.tsx`, `WorkRows.tsx` (the Threads and Event box rows), `WorkDialogs.tsx`, a thread's pull request `src/shared/pull-request.ts` and its chip `src/renderer/views/chat/PullChip.tsx` with its state glyphs `pull-glyphs.ts`, a thread's plan usage ring `src/renderer/views/chat/UsageRing.tsx` and the Usage panel it opens `ThreadUsage.tsx`, a task's thread in the chat's form `ThreadChat.tsx` (on the Threads page and as a tab of the inspector) with its pieces in `WorkThreadTranscript.tsx`, its copyable where line `WhereCopy` in `WorkWhere.tsx`, and the git state under a bot's folder `src/renderer/views/bots/GitStateLine.tsx`; iPhone `apps/ios/Kit/Sources/CodyncKit/Models/WorkTask.swift`, `OlderThreads.swift` (a page of older threads and the list paged so far), `ThreadKeep.swift` (the Delete old threads choices), `CodyncUI/Store/BotStore+OlderThreads.swift` (loading them), `WorkThread.swift` (a thread's rules: who takes messages, the where line, the git state), `CodyncUI/Bots/WorkTimeline.swift`, `CodyncUI/Bots/GitStateRow.swift`, `CodyncKit/Models/ThreadSections.swift` (the Threads list's sections and grouping), `CodyncUI/Bots/ThreadList.swift` (the Threads tab's list), `CodyncUI/Bots/ThreadMenu.swift` (a thread's menu: the row's long press and the page's ⋯), `CodyncUI/Chat/NewThreadView.swift` (the Threads tab's New thread page, which becomes the thread's chat once sent), `CodyncUI/Bots/ListSearch.swift` (the Bots, Threads and Workflows tabs' search field), `CodyncUI/Bots/WorkQuestion.swift` (Stop's and Cut in's dialogs, shared with the details' rows), `CodyncUI/Chat/WorkCapsule.swift`, `ThreadChatView.swift` (the task's thread in the chat's form, pushed on the Threads tab or inside the details sheet), its header's `CodyncUI/Chat/UsageRing.swift` (its model `CodyncKit/Models/PlanRing.swift`) and `ThreadUsageSheet.swift`, the shared `CodyncUI/RenameSheet.swift`, `CodyncUI/Store/BotStore+Thread.swift`, a thread's pull request `CodyncKit/Models/PullRequest.swift` and its chip `CodyncUI/Chat/PullChip.swift` with its state glyphs `CodyncUI/Resources/PullIcons.xcassets`; Android `core/` `Work.kt`, `WorkThreads.kt`, `PullRequest.kt` (a thread's pull request) and `app/` `WorkCapsule.kt`, `WorkTimeline.kt`, `WorkRows.kt`, `WorkWords.kt`, `AppStoreWork.kt`, `AppStoreThreads.kt`, `PullChip.kt` (its chip; its state glyphs are `design/src/main/res/drawable/pull_*.xml`), `ThreadChat.kt` (the task's thread in the chat's form, pushed on the Threads tab or inside the details sheet), `ThreadMenu.kt` (a thread's menu: the row's touch and hold and the page's ⋯), `UsageRing.kt` (its model `core/PlanRing.kt`), `ThreadUsage.kt` (the Usage sheet), `ThreadsView.kt` (the Threads tab's list, and the thread chat pushed over it), `NewThread.kt` (its New thread), `ListHeader.kt` (header buttons and the list tabs' header: account, title and subtitle, search field); terminal `host/src/tui/app/work.rs`, `app/thread_keep.rs` (the palette's Delete old threads), `manage/work.rs`, `manage/older.rs` (a bot's older threads under Recent, a page at a time), `manage/threads.rs` (a task's thread: its keys and composer), `view/work.rs`, `view/thread.rs` (the thread page), `sheets/details_view.rs`, and the Work page `manage/all_work.rs` + `sheets/all_work_view.rs` |
| Plan threads (a read-only thread that keeps a plan and starts work from it) | `host/src/chat/work/plan/` (`mod.rs` `/plan`, `/start`, opening one and its rows, `tools.rs` `save_plan`, `propose_start_work`, `open_plan`, `start.rs` the start card, the card for the lead's `open_plan` and the working thread, `copy.rs` the copy of a folder in a temporary folder, `prompts.rs`), `host/src/store/plans.rs` (the plans table), `host/src/sandbox/` (whether plan mode is available, `unavailable_for`); desktop `src/shared/plans.ts`, `views/chat/PlanPanel.tsx`, `PlanLines.tsx`, `PlanNotice.tsx`; iPhone `CodyncKit/Models/PlanThread.swift`, `CodyncUI/Chat/PlanSheet.swift`, `PlanRows.swift`, `CodyncUI/Store/BotStore+Plans.swift`; Android `core/Plans.kt`, `app/` `PlanViews.kt`; terminal `host/src/tui/manage/plan.rs`, `view/plan.rs`; [plan threads](../plans/plan-threads.md) |
| Beside the chat, not threads: follow-ups and `/side` questions | `host/src/routines/follow_up.rs`; `host/src/chat/side.rs` (a throwaway agent through `chat/oneshot.rs`, in the OS sandbox; its approval cards in `chat/side/cards.rs`) |
| Voice calls (the call, the voice's instructions and tools, transcripts, call lines) | `host/src/chat/calls/` (`mod.rs`, `context.rs`, `project.rs` the git state, `tools.rs`, `announce.rs` what the voice hears while the call lasts, `speech.rs` text as a voice says it); the user's messages it relays go through `host/src/chat/messages.rs` like typed ones; clients' `CallLink` (iPhone `CodyncUI/Call/CallLink.swift`, desktop `views/call/call-link.ts`, Android `core/Calls.kt` + `HostCallLink.kt`) and call rows (`CallRows`); the call on the iPhone's Lock Screen (`CodyncUI/Call/CallActivity.swift`, the Live Activity) and Android's call notification (`VoiceService.kt`) |
| Dev servers (programs a bot keeps running) | `host/src/dev_servers/` (`run.rs` starting and stopping, `scan.rs` restoring and reading ports, `ports.rs`, `tools.rs` the bot's tools, `logs.rs`, `detected.rs` what a bot left running through its shell, `platform.rs`); desktop `views/chat/DevServersSection.tsx` (+ `src/shared/dev-servers.ts`); iPhone `CodyncUI/Bots/DevServersSection.swift`; Android `DevServersSection.kt`; terminal `host/src/tui/manage/dev_servers.rs` and `view/dev_servers.rs` |
| Team management (bots creating and changing bots) | `host/src/chat/manage.rs`, the team lock in `chat/manage/writes.rs`; the gate for Codync's own actions (team changes, dev servers: the mode or an approval card) in `chat/own_action.rs`, the card a stored action (`host/src/actions/`, rows in `store/actions.rs`) posted by `Cmd::ShowAction` in `agent/bot/updates.rs` |
| codync-network (your computers' network) | `host/crates/network` (the crate: roster, letters, reach, budgets, `rules.rs`; `node/endpoint.rs` for where a computer is; `sessions.rs` which coding agent's session an MCP server serves), `host/src/network/` (one node per network in `mod.rs`, the saved networks in `saved.rs`, its bots' address names in `handles.rs`, its rules as its rows of the access rules (`host/src/access.rs`), coding agents' sessions and their mail in `sessions.rs` (reads kept until acknowledged in `sessions/inbox.rs`, the cloud assistants' mailboxes in `sessions/cloud.rs`), the `network*` methods, `networkView` and the `network` event in `api.rs`), calls between hosts in `host/src/network/calls.rs` (routes each network's incoming calls by `op`), [remote computers](../features/remote-computers.md) in `host/src/remote_work/` (`grants.rs`, what other computers' bots may do here; their activity in `host/src/store/remote_activity.rs`), `host/src/network_cli.rs` (+ `network_cli/setup.rs`, `setup/hooks.rs`: each coding agent's MCP server and hooks); across-computer bot requests in `host/src/chat/team/remote.rs`, a session's mailbox tools in `host/src/chat/team/mailbox.rs`; desktop `apps/desktop/src/renderer/views/settings/NetworkSection.tsx`, `NetworkCard.tsx`, `NetworkSheets.tsx`, `RuleSheet.tsx`, `SessionsCard.tsx` (coding agents' sessions; e2e `e2e/network-sessions.spec.ts`) and the bot editor's Activity section in `views/bots/BotEditorView.tsx` (e2e `e2e/bot-activity-rows.spec.ts`; + `store/network.ts`, `lib/network-copy.ts`, `src/shared/network.ts`); iPhone `apps/ios/Kit/Sources/CodyncUI/NetworkSheet.swift` (+ `CodyncKit/Models/Network.swift`); Android `NetworkSheet.kt`, `AppStoreNetwork.kt` (+ `core/Network.kt`); terminal `host/src/tui/manage/network.rs`, `network_setup.rs`, `network_rules.rs` and `view/network.rs`, `view/network_rules.rs` |
| Text the host adds to an agent's prompt ([prompt format](prompt-format.md)) | `host/src/prompt/` (`tag.rs` every tag, `attrs.rs` the attribute values that are states, `element.rs` the builder and nonce, `escape.rs`, `note.rs`, `read.rs` reading a prompt's own words back) |
| Prompt snapshots and memory | `host/src/chat/context.rs` (`context/missing.rs` the paragraphs a frozen prompt predates, told once), `memory/` (`api.rs` the apps' read-only view, `tools.rs` and `file_tools.rs` the MCP tools, `files.rs` the folders and scan, `turns.rs` which bot's turn a found change is credited to, `file_api.rs`, `dream.rs`, `import.rs`); the rules in `host/crates/memory` (`codync-mem`: files and facts in `files/`, dreaming in `dream/`, tombstones in `store.rs`, the old entries in `legacy.rs`); harnesses' own memory turned off in `host/src/agent/own_memory.rs` (each harness's switch in `host/crates/agent/src/own_memory.rs`) |
| Identity, encryption and direct channel | `host/src/remote/identity.rs`, `crypto.rs`, `channel.rs` |
| Host cloud state and relay connection | `host/src/remote/cloud.rs`, `cloud_url.rs`, `relay.rs` |
| Codync Cloud computers (host side: self-claim, sleep, cloud updates, its name; the keeper that holds its secrets) | `host/src/remote/claim.rs`, `managed.rs`; `host/src/keeper/` (`store.rs` sealed secrets, `socket.rs` control socket, `proxy.rs` the local proxy that adds keys, `unlock.rs` its key from the cloud, `update.rs`, `client.rs` the host's side, `protocol.rs` what they say); Cloudflare Worker `cloud/src/routes/cloud-computers.ts`, `cloud-keeper.ts`, `cloud-host.ts`, `cloud-setup.ts`, providers in `cloud/machines/` |
| OS sandbox for a process tree, with no agent or app in it (the `codync-sandbox` crate; [Codync sandbox](../features/codync-sandbox.md)) | `host/crates/sandbox/src/`: `lib.rs` (`wrap`, `exec`, `probe`, `Support`), `policy.rs` (`Policy`: writable, locked, hidden, readable, network), `env.rs` (`EnvFilter`), `locks.rs` (`Snapshot`: locked paths kept by copy where the kernel can't block them), `macos.rs` (Seatbelt profile), `linux.rs` (Landlock, and which Linux backend runs), `bwrap.rs` (bubblewrap arguments and the network-off seccomp filter), `restore.rs` (putting a locked path back without following a symlink); `vendor/codex/` (Codex's Seatbelt base rules, `UPSTREAM.md`); `tests/escapes.rs` (the known escapes, run for real); `.github/` the mirror's own CI, inert here |
| Operating the computer, with no policy in it (the `codync-computer` crate, not published yet; [computer use](../features/computer-use.md)) | `host/crates/computer/src/`: `cua/` (the computer-use driver: `mod.rs` the tools offered, results as the agent reads them and the `Driver` trait, `daemon.rs` running it on Windows and Linux, `tools.json`), `atspi/` (the focused field on Linux), `uia.rs` (the focused field on Windows, and writing into it), `session.rs` (which desktop session runs). Who may use the computer and what `type_login` may type where stay in `host/src/screen/` |
| What the host and the screen helpers say on `screen.sock` (the `codync-screen-protocol` crate, never published; used by the host and `apps/screen-linux`) | `host/crates/screen-protocol/`: `src/` (requests with their replies, notifications, ICE candidates and their bounds), `fixtures.json` (a message of every kind), `schema.json` (written from the types, read by `apps/screen-macos-tests`) |
| Handoff state a new host restores ([host handoff state](../plans/host-handoff-state.md#the-mechanism)) | `host/src/store/durable.rs` (the `durable` table, `Durable`, `Put`, older hosts' kv rows imported), `host/crates/handoff-derive/` (`#[derive(Handoff)]`: every field of `Actor`/`Conn` classified), the kinds in `host/src/agent/shim/kept.rs` (`actor`) and `host/src/agent/bot/inflight.rs` (`turn`); stored samples of every version in `host/tests/fixtures/durable/<kind>/v<N>.json` |
| Running a plan thread's agent in the OS sandbox (host side) | `host/src/sandbox/`: `mod.rs` (`Profile`: off, plan and side read only, an outside app's thread; `prepare`, `wrap_command`, `support`), `policy.rs` (the read-only policy from the agent's footprint and Codync's lock and hide lists), `token.rs` (the scoped MCP token a sandboxed plan thread's servers get), `run.rs` (`codync-host sandbox-run`); `host/crates/agent/src/footprint.rs` (each agent's state folders, settings to lock, sign-in variables and how its own sandbox is turned off) |
| The agents themselves, with no app in it (the `codync-agent` crate; the host calls `codync_agent::init` at start; every feature in [codync-agent](../features/codync-agent.md)) | `host/crates/agent/src/`: `setup.rs` what the host hands it (`init`), `backends.rs` (+ `backends/catalog.rs` the known harnesses, `backends/sign_in.rs`, `backends/search_path.rs`, `backends/install_info.rs` where an agent on this computer comes from, `backends/workbuddy.rs` the CLI inside the WorkBuddy app), `registry.rs`, `node.rs` Node.js for npm agents, `acp.rs` (+ `acp/capabilities.rs` what `initialize` says the agent can do, `acp/request.rs` the agent's requests, answered by themselves when dropped, `acp/session.rs` a session's prompt, cancel and steer, `acp/late_stop.rs` a stopped turn Kilo leaves unanswered, `acp/auth.rs` the sign-in methods it advertises, `acp/models.rs` its models and their settings, `acp/calls.rs` what it said of a tool call before, put back where a later message leaves it out, `acp/claude.rs` Claude's `_meta`, `acp/first_session.rs` oh-my-pi's first starts taking turns, `acp/codebuddy.rs`, `acp/exit.rs`, `acp/shimmed.rs` an agent reached through its shim, `acp/unshimmed.rs` the same calls on Windows), `shim.rs` (+ `shim/serve.rs`) the shim that keeps an agent through an app restart ([agent-shim.md](agent-shim.md)), `events.rs` the typed `session/update` events (+ `events/claude.rs` what Claude's adapter adds in `_meta.claudeCode`: a call's subagent launch and what it reported; `events/task.rs` the background work it reports), `process.rs` (+ `process_unix.rs`, `process_windows.rs`) the tree an agent starts, `proxy.rs` (+ `proxy/macos.rs`) the proxy variables an agent starts with (loopback direct, the macOS system proxy passed on), `modes.rs`, `config.rs`, `shell.rs` the platform shell, `mcp_names.rs` MCP servers renamed where Codex's or pi's own config would hide them, `pi.rs` the launcher that hands pi its servers and reports a failed turn, `own_memory.rs` each harness's own memory switch, `accounts.rs` more than one login per agent (`accounts/agents.rs` how each agent keeps a login in a folder, `accounts/slot.rs` what the folder shares, `accounts/identity.rs` who it signs in), `codex_app.rs` Codex's own API (`codex app-server`), `usage.rs` each agent's plan limits (`usage` feature: `usage/<agent>.rs` one reader per agent, `usage/command.rs` running a CLI, `usage/acp_read.rs` an ACP slash command, `usage/reading.rs` one reading at a time and where one stopped) |
| Claude Code and Codex, natively ([native adapters](native-adapters.md)) | `host/crates/agent/src/native.rs` (`run`, `Record`), `native/claude.rs` and `native/codex.rs` (readers), `native/to_acp.rs`, `native/serve.rs` (the ACP server side), `native/claude/` and `native/codex/` (one session each: `agent.rs`, `session.rs`, `config.rs`, …), `native/fixtures/`; the `agent-native` subcommand in `host/src/main.rs` |
| Agent sign-in, setup terminal, other logins | `host/src/agent/auth.rs` (+ `auth/agent.rs` starting an agent and its own sign-in, `auth/models.rs`, `auth/model_cache.rs` the lists kept per login; reading the advertised methods and models is `host/crates/agent/src/acp/auth.rs` and `acp/models.rs`), `login_profiles.rs` (an agent's other logins: `login_profiles/account.rs` the account kind's folder and sign-in, `login_profiles/keys.rs` the API key kind's variables), `term/mod.rs` (setup and bot terminals) + `term/setups.rs` (installs that run on without a client: `agentSetups`) |
| Fast mode (session config option) | `host/crates/agent/src/config.rs`, `agent/bot/fast_mode.rs` |
| Rewind and double Esc | `host/src/agent/bot/rewind.rs` (`Cmd::Rewind`, the folder through `agent/versions.rs`), `host/src/api/bots.rs` (`rewind`, `rewindPoint`), the recap in `agent/fallback/carry.rs` (`Change::Rewind`); terminal `host/src/tui/app/rewind.rs`, `tui/app/double_esc.rs`; desktop `src/shared/rewind.ts` (gate, draft rule), `src/renderer/views/chat/rewind.ts`, `RewindDialog.tsx`, `double-esc.ts`; iPhone `CodyncKit/Models/Rewound.swift`, `CodyncUI/Chat/RewindDialog.swift`; Android `app/` `Rewind.kt`; [rewind](../features/rewind.md) |
| Agent modes (Permissions) | `host/crates/agent/src/modes.rs` (the modes, Auto, Codync's `ask` / `approveAll`, `switch`, `asks_nothing`), `agent/bot/modes.rs` (each session's mode), `agent/auth/models.rs` (`agentModels`, `InFlight`), `store/schema.rs` (`approvals_to_modes`); terminal `host/src/tui/app/permissions.rs`; iPhone `CodyncKit/Models/AgentMode.swift` (`ModeChoice`), `CodyncUI/Chat/ModeMenu.swift`; Android `core/AgentMode.kt` (`ModeChoice`), `ModeMenu.kt`; desktop `src/shared/agent-mode.ts` (`ModeChoice`), `views/bots/mode-menu.ts` |
| Marketplace, Composio, connector OAuth | `host/src/market/` |
| Skills a bot writes (`save_skill`) | `host/src/chat/skills.rs`, stored by `host/src/market/skills.rs` |
| Artifacts (`publish_artifact`) and a chat's Library | `host/src/chat/artifacts.rs`, `library.rs`; desktop `apps/desktop/src/renderer/views/library/` (+ `src/main/artifacts.ts`); iPhone `apps/ios/Kit/Sources/CodyncUI/Artifacts/` (+ `Store/ArtifactCache.swift`, `BotStore+Artifacts.swift`); Android `ArtifactCardView.kt`, `ArtifactViewer.kt`, `ArtifactWebView.kt`, `LibraryView.kt`, `AppStoreArtifacts.kt` (+ `core/Artifact.kt`, `core/Library.kt`); terminal `host/src/tui/net/artifacts.rs`, `manage/library.rs` |
| Screen bridge and built-in MCP tools | `host/src/screen/`, `mcp.rs` |
| Swift transport and cloud API | `apps/ios/Kit/Sources/CodyncKit/Client/` |
| Account aggregation / one host mirror | `apps/ios/Kit/Sources/CodyncUI/Store/AccountStore.swift` / `BotStore.swift` (+ `BotStore+Connection`, `+Sync`, `+Sending`, `+Actions`, `+Plugins`, `+Cache`, `+Shortcuts`); `BackgroundWrite.swift` (the mirror cache and Live Activity icons written off the main thread, in order, with background time) |
| iPhone chat, replies, composer and trace | `apps/ios/Kit/Sources/CodyncUI/Chat/` |
| Reusable iPhone UI chrome | `apps/ios/Kit/Sources/CodyncUI/Chrome.swift`, `Controls.swift`, `MenuItem.swift` (system menus: `MenuItem`, `.contextActions`, `DropdownMenu`), `SystemDialogs.swift` (system dialogs: `.confirmation`, `.notice`), `Dialog.swift` (`.textPrompt`), `Platform.swift` |
| iOS navigation, pairing, account, settings, computer management | `apps/ios/Views/RootView.swift`, `BotListView.swift`, `ThreadsTab.swift`, `ChooseComputerView.swift`, `PairingView.swift`, `AccountSwitcherView.swift`, `SettingsView.swift`, `ComputersView.swift`, `ComputerConnectionRows.swift` |
| Apple account sessions / public environment config | `apps/ios/App/AccountSession.swift`, `apps/shared/Config/` |
| Desktop local host / SSH lifecycle | `apps/desktop/src/main/host-controller.ts`, `ssh.ts` |
| Desktop store, chat and controls | `apps/desktop/src/renderer/store/bot-store.ts` (actions; state in `bot-mirror.ts`, events stream in `bot-sync.ts`), `views/chat/`, `components/` |
| Cloud routes / authentication / relay | `cloud/src/index.ts`, `api.ts`, `routes/`, `auth.ts`, `relay.ts` |
| Cloud assistants (the MCP connector at mcp.codync.dev) | `cloud/src/routes/assistant.ts` (MCP, OAuth metadata, routing to computers), `host-calls.ts` (the relay DO's calls to its host), `assistant-clients.ts` (each assistant app's address on the account); `host/src/chat/team/assistant.rs` (the setting, the tools, the running requests and their reply letters), `host/src/chat/team/cloud_mail.rs` (bots' and sessions' letters to `x@cloud`), `host/src/remote/assistants.rs` (the account's assistant apps, renamed or forgotten, and their mailboxes here); their card in desktop `views/settings/CloudAssistantsCard.tsx` (+ `lib/cloud-assistants.ts`), iPhone `CodyncUI/CloudAssistantsCard.swift`, Android `CloudAssistantsCard.kt` and terminal `tui/manage/network_assistants.rs` + `tui/view/network_assistants.rs`; the switch in desktop `apps/desktop/src/renderer/views/settings/ComputersView.tsx` (+ `store/cloud.ts`) and terminal `host/src/tui/manage/network.rs`; shown read-only in the iPhone and Android network sheets |
| Access rules (one table of who may do what here: cloud assistants, sessions, apps, other computers) | `host/src/access.rs` (the table, `Level`, `Kind`, matching and saving; each network's rows as its node's rules), `access/api.rs` (`networkView`'s `accessRules`, `setAccessRules`, `applied` after every change), `access/migrate.rs` (the one-time migration), `access/switches.rs` (the older apps' Cloud assistants and Reachable by cloud assistants switches as views of the table); desktop `views/settings/AccessRulesCard.tsx`, `AccessRuleSheet.tsx` (+ `lib/access-rules.ts`, `store/network.ts`); iPhone `CodyncKit/Models/AccessRules.swift`, shown in `CodyncUI/NetworkSheet.swift`; Android `core/AccessRules.kt`, `NetworkSheet.kt`; terminal `host/src/tui/manage/mcp_access.rs` + `tui/view/mcp_access.rs` |
| MCP access (outside apps driving threads, routines and workflows) | `host/src/chat/team/control/` (tool classes and the checks `access.rs`, levels from the access rules above, apps and tokens `clients.rs`, tools `threads.rs`, `runs/`, `capabilities.rs`, schemas `schema.rs`), `host/src/chat/work/external.rs` (threads an app starts), `host/src/api/mcp.rs` (the management methods); desktop `apps/desktop/src/renderer/views/settings/McpAccessSection.tsx` + `lib/mcp-access.ts`; terminal `host/src/tui/manage/mcp_access.rs` + `tui/view/mcp_access.rs`; the cloud copy of the tools `cloud/src/routes/assistant-tools.ts` |
| Push encryption / APNs delivery / decryption | `host/src/remote/push.rs`, `relay/src/`, `apps/ios/NotificationService/` |
| Widget and activity rendering | `apps/ios/Kit/Sources/CodyncKit/Design/`, `apps/ios/Widgets/` |
| Android screens (one file per iOS view: `BotListView.kt`, `ChatScreen.kt`, `BotDetailsView.kt` (+ `BotSettingsForm.kt`, `BotTemplateView.kt`), `ChooseComputerView.kt`, `PairingView.kt`, `SettingsView.kt`, `ComputersView.kt`, …) | `apps/android/app/src/main/kotlin/com/codync/android/` |
| Android components and glass | `apps/android/design/` (`Controls.kt`, `Chrome.kt`, `Sheet.kt`, `Menus.kt`, `SystemDialogs.kt` (`ConfirmationDialog`, `NoticeDialog`), `Dialog.kt` (`TextPrompt`), `Glass.kt`) |
| Android transport, pairing and wire models | `apps/android/core/` (`EncryptedChannel.kt`, `HostConnector.kt`, `Pairing.kt`, `Compatibility.kt`) |
| Android widgets, Live updates, push | `apps/android/app/` (`CodyncWidgets.kt`, `WidgetCards.kt`, `LiveUpdateGallery.kt`, `PushService.kt`) |

## Dependency rules

- `CodyncKit` owns serializable models, clients and rendering primitives shared with widgets. It must not import `CodyncUI` or ClerkKit.
- `CodyncUI` owns the iPhone app's observable stores and screens. App-specific lifecycle, OAuth configuration and device hooks belong in `apps/`.
- Each `BotStore` (Swift, and its TypeScript port in the desktop app) talks to one computer. `AccountStore` aggregates stores and routes by `BotReference`; bare bot IDs are not globally unique.
- The host owns routing, reply quotes, permissions and group turn scheduling. Clients render these results; they do not reimplement host policy.
- Android: `core` is plain JVM (no Android or Compose imports) and `design` holds no I/O; `app` uses both. Like the other clients it renders host state and sends intents, never product logic.
- `cloud/` transports encrypted chat traffic and manages account metadata. `relay/` delivers APNs pushes. The two Cloudflare Workers have separate configuration and tests. `private-relay/` is a single-process subset of the cloud relay protocol for a person's own computers. It is not the APNs Cloudflare Worker.

## Names

One thing has one word: on screen, in the user manual, in what a bot is told, in code and on the wire. The
"Never" column lists the words that word replaces; a new name for something here is a change to this table first.

**Chat, thread, coordinator, worker.** Two of these are conversations, two are the agents working in them:

| | The conversation | The agent working in it |
|---|---|---|
| Main | **chat** | **coordinator** |
| Away from the chat | **thread** | **worker** |

- A bot owns one chat and the threads started for its tasks. The chat has one coordinator; each thread has one
  worker. The coordinator hands work out (tasks in the event box), the workers do it and report back to it.
- The conversation is what stays: its transcript, cards and library. The agent is what works in it right now: its
  process and its **session**, what it remembers. A coordinator or worker can change session (a full context, a
  reset) while its chat or thread goes on.
- Coordinator and worker are roles, not a process or a session: a worker whose thread moves to a fallback agent or
  login, gets a new session or is started again is still that thread's worker.
- The apps and the user manual speak to the user of the chat and threads; coordinator and worker are the words of
  `docs/`, designs and what agents are told. The manual may use them where it explains how the work runs.
- A Cloudflare Worker (`cloud/`, `relay/`, `discord/`) is always written out as **Cloudflare Worker** in `docs/`, never
  a bare *Worker*, so it is never read as the role. *Worker tools* are the thread, routine and workflow tools of MCP
  access (`worker_capabilities`), not the role.
- Say *the chat* or *the thread* for where something is said or shown, *the coordinator* or *the worker* for who
  decides, acts, asks or reports. *The bot* stays right for the whole of it (its name, settings, memory).
- In code a thread and its worker are one thread bot (`BotConfig::thread_of`, id `thread-<uuid>`, an actor of its
  own); the chat and its coordinator are the bot's own row and actor (`thread_of` empty).

| Term | Meaning | Never |
|---|---|---|
| bot | What the user builds and talks to: one agent combined with a profile (name, avatar, instructions), working folder, memory, skills, routines and connectors. A group is also a roster entry with `kind: group` | agent, assistant |
| lead bot | The bot the user reaches first: calls, Siri and shortcuts without a bot go to it, and it manages the others | lead agent |
| agent | A coding tool Codync composes into bots (Claude Code, Codex, …) and its ACP adapter. Code that picks and starts one says `backend` | harness |
| `agent@computer` | A codync-network address: whoever can take a letter there, whether a bot, a bare agent session (Claude Code, Codex) or a person at a terminal | |
| chat | Main, persistent conversation with a bot or group. A bot's chat has its coordinator working in it; a group's has its members | conversation, main chat; `Thread*` in code |
| coordinator | The agent working in a bot's chat: it talks with the user, answers short things itself, puts the rest in the event box as tasks, reads the workers' reports and tells the user what came of them. One per bot; in code the bot's own actor and agent (`agent/bot/`, `thread_of` empty) | main agent, the chat (for the agent) |
| turn | One message to a chat or a thread, up to the end of its coordinator's or worker's answer to it | task |
| work | Everything a bot does away from its chat: its tasks and the threads that do them. Uncountable; the Work page and the capsule above the composer show it | background (as a noun), "a work" |
| task | One piece of work, handled on its own: `title`, `brief`, where it came from, a status (`waiting`, `working`, `needsYou`, `done`, `failed`, `stopped`) and, once done, its report. It exists from the moment it is put in the event box | item, job; task for a turn of the chat |
| thread | The conversation where a bot's task is done away from the chat, started for it. Like the chat, it has its own transcript, and a worker working in it. It holds one task at a time and may go on to the next; the user can write to it. A task that waits has no thread yet. In code a thread bot (`BotConfig::thread_of`, id `thread-<uuid>`) | task (the old code name), agent, worker (for the conversation), session |
| worker | The agent working in a thread: it does the task from its brief, asks through the thread's cards and hands back the report. One per thread, with its own agent process; it can change session while the thread and its transcript stay. In code the thread bot's actor and agent | thread (for the agent), subagent |
| event box | Where a bot's tasks wait until a thread takes them | box alone on screen, queue |
| threads at once | How many threads one bot runs at the same time (`maxThreads`, 1 to 99 or Unlimited) | place, slot, agents at once |
| brief | What a task's worker is told to do; written by the coordinator, a routine or another bot | prompt |
| report | What a worker hands back when its task ends; the coordinator turns it into a message in the chat | result (the field inside a report keeps the name) |
| reply | A user message answering an earlier message of its chat, with that message's quote | |
| group | Chat with several bots and the user; no agent process of its own | group chat as a different thing, team |
| section | A named part of the bot list | folder |
| lane | Destination of a turn: a bot's own chat or a group's | |
| session | What the agent remembers right now of a chat or a thread: its ACP context. Each chat and thread has one at a time and keeps going when it gets a new one ([when](../features/context-and-memory.md#transcript-context-and-memory)); its transcript stays. A group has none. Codex's own word for a session is thread | conversation, thread |
| steps | What a bot thinks and which tools it calls inside one turn | thinking details |
| trace | Full chat, steps included (on screen: Full conversation) | transcript for the same thing |
| details | The panel beside a chat: details, library, memory, settings | |
| library | A chat's artifacts and shared files | |
| working folder | The folder a bot works in. A **project** is one the user picked; an **own folder** is the one Codync gives a bot without a project | workspace |
| worktree | A git worktree a thread gets by its bot's worktree mode (another thread already works in the same repository, or always) or its task's own place | |
| approval | A bot asks before it acts; shown as an approval card | permission (for one request) |
| permission | A standing grant: a system one (screen recording) or a bot's permission setting | approval (for a setting) |
| needs you | The state of a bot or task that waits on the user: an approval, a choice or a sign-in | needs input |
| computer / host | User-facing paired environment / the daemon that serves it (on screen only where it is installed or repaired) | machine |
| device | A phone or computer that connects to a computer | |
| cloud / relay | Account + E2E service / context-dependent transport or APNs Cloudflare Worker; always name the directory when ambiguous | |
| cloud computer | A computer started through Codync Cloud | |
| call | Talking to a bot by voice | |
| remote screen / computer use | A person looks at and controls a computer / a bot uses its apps. Computer access is the settings page for both | |
| connector | An MCP server added to Codync; skills and connectors come from Extensions | MCP server (outside the paste-a-config screen), plugin |
| routine / run | Work a bot does on a schedule or a webhook / one time it does it. A run is a task in the event box | scheduled task |
| follow-up | A later turn a bot sets for itself, once | reminder |
| warm patch | While a session's prompt cache is warm, a change to what Codync put in its context (instructions, memory, profile, computers, connectors, settings) goes in front of the next message as a `<warm_patch>`, never by rewriting the system prompt or tool list ([cold rebase](../plans/cold-rebase.md)) | update note, reminder |
| cold rebase | Once that cache has expired and nothing of the bot's runs, the host rebuilds the session's instructions and MCP servers from the current state before the next turn, folding the warm patches in | refresh, re-render |
| login profile / account | One sign-in or API key of an agent / the user's Codync account | |

Use lowercase repository folders; PascalCase folders inside Swift targets. Swift files follow their main type (`UpperCamelCase.swift`), Rust uses `snake_case.rs` (a folder module is `name/mod.rs`), TypeScript uses `kebab-case.ts`, and React components use `PascalCase.tsx`. Prefer one main type per file; small related view siblings can share a plural file such as `ChatRows.swift`.

Role suffixes: `View`, `Row`, `Card`, `Window`, `Store`, `Controller`; button styles describe the effect (`PressScale`). Keep feature vocabulary aligned across Swift, the desktop app, Rust and the terminal client.

UI-specific rules, including the native iPhone toolbar exception and the desktop controls, live in [UI conventions](../design/ui-conventions.md).
