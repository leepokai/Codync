# Codync documentation

Current documentation describes the checked-out implementation. Index last checked against the tree: **2026-12-04**.
Source review, a passing build, local integration tests and production acceptance are different checks; a feature documented here is not a claim that its deployed service has been verified.

## Start here

| Task | Read |
|---|---|
| Brief another agent or thread, answer its design question, or propose a design | The pages for that area in this index; name them in the brief as its source of truth |
| See where the product is heading | [Roadmap](roadmap.md) |
| Find a module or decide where a file belongs | [File structure](architecture/file-structure.md) |
| Understand clients, host, cloud and data ownership | [Architecture](architecture/overview.md), [conversation runtime](architecture/conversation-runtime.md) |
| Add or change text the host puts in an agent's prompt (notes, briefs, reports, tags) | [Prompt format](architecture/prompt-format.md) |
| Understand where Codync's instructions and tools reach the model, the prompt cache, warm patches and the rebase | [Agent prompt and cache](architecture/agent-prompt-and-cache.md) |
| Change who may reach a computer (sign-in, accounts, pairing) | [Connections and accounts](architecture/connections.md) |
| Change what an outside app, a thread or another bot may make a bot do, and at which level it runs | [Permissions](architecture/permissions.md) |
| Change how a bot's agent process survives a host restart | [Agent shim](architecture/agent-shim.md) |
| Change how Claude Code or Codex is driven (stream-json, app-server, Codync's own ACP adapter) | [Native adapters](architecture/native-adapters.md) |
| Understand how a bot's chat, threads, event box, seats, locks and reports fit together | [Bots, threads and work](architecture/conversation-runtime.md#bots-threads-and-work), then [work](features/work.md) |
| Work on the macOS, Linux and Windows desktop app (Electron) | [Desktop app](architecture/desktop-app.md), [desktop styles](guides/desktop-styles.md) |
| Build, install, restart and run checks | [Development](guides/development.md), [Codync Dev beside production](guides/dev-app.md), [build cache for new worktrees](guides/build-cache.md), [Xcode build cache](guides/xcode-build-cache.md) |
| Make, review, test and land a code change | [After code change](guides/after-code-change.md), [pull request loops](guides/pr-loops.md), [into dev](guides/clean-code.md#into-dev-through-a-pull-request), [test stack](guides/test-stack.md) |
| See what a change does to the app's screens, or add a screen to the pictures | [UI screenshots](guides/ui-screenshots.md) |
| Work beside other agents, brief one, commit, open a pull request, answer someone else's | [Several agents share `dev`](guides/working-together.md), [issue and PR review](guides/issue-pr-review.md) |
| Bump the version, or ship a change | [Versioning](guides/versioning.md), [GitHub releases](guides/development.md#github-releases) |
| Add or change interface text in any language | [Interface languages](guides/localization.md) |
| Write or refactor code in any module | [Clean code](guides/clean-code.md), [host logging levels](guides/logging.md) |
| Change something users see or do (keep the codync.dev manual current) | [User docs](guides/user-docs.md) |
| Change an iPhone or desktop screen or button | [UI conventions](design/ui-conventions.md) |
| Decide how something looks (color, type, spacing, cards) | [Visual language](design/visual-language.md) |
| Show that something is new (dots) | [Notification dots](design/notification-dots.md) |
| Change the composer | [Composer behavior and checks](guides/composer.md) |
| Ship app and host updates | [Updates](guides/updates.md), [client and host compatibility](reference/compatibility.md) |
| Add, rotate or remove a key or secret | [Secrets](reference/secrets.md) |
| Check again what providers say of their prompt caches (times, prices), which *Compact while idle*'s recommended values follow | [Prompt caches](reference/prompt-caches.md) |
| Plan and build Android | [Android plan](plans/android-app.md), [Android status](../apps/android/README.md) |
| Test a phone over Cloudflare instead of LAN, or a `cloud/` change on a local Cloudflare Worker | [Cloudflare testing](guides/cloudflare-testing.md) |
| Test cloud computers (Codync Cloud), isolated per worktree or on the persistent Dev | [Cloud computer testing](guides/cloud-computer-testing.md) |
| Configure dev/main or deploy the services | [Environments and deployment](guides/environments-and-deployment.md) |
| Run the host on a Linux server or cloud VM | [Linux servers](guides/linux-servers.md) |
| Reproduce or check something on Windows (CI's Windows runner, or the optional UTM VM) | [Windows testing](guides/windows-testing.md) |
| Test on a real second computer (build and install Codync Dev on the Mac mini) | [Mac mini testing](guides/mac-mini-testing.md) |
| Test codync-network locally (crate tests and two daemons, Mac and Lima VM) | [codync-network testing](guides/codync-network-testing.md) |
| Triage issues and PRs against the roadmap | [Roadmap maintenance](guides/roadmap-maintenance.md) |
| Set up accounts, approvals or desktop SSH | [Accounts and SSH](guides/accounts-and-ssh.md) |
| Check connectors against live services | [Connector verification](guides/connector-verification.md) |
| Change what bots on other computers may do here (codync-network rules) | [codync-network](features/codync-network.md#ceilings-auto-and-ask), [network request risks](reference/network-request-risks.md) |
| Change transport or cryptography | [Remote protocol](reference/remote-relay.md) and [shared vectors](reference/fixtures/README.md) |
| Keep dependencies current (Dependabot's weekly pull requests and how they are merged) | [Dependency updates](guides/dependency-updates.md) |
| Review an issue or pull request | [Issue and PR review](guides/issue-pr-review.md) (the `review-issue-pr` workflow) and its [security check](guides/security-check.md) |
| Record or patch around an agent's bug, or check whether upstream fixed one | [Upstream agent bugs](upstream-agents/README.md) (one page per agent) |
| Look into errors or failed turns users hit | [Usage analytics](features/analytics.md), [analytics events](reference/analytics-events.md), [iPhone crash tracing](guides/iphone-crash-tracing.md), [investigations](#investigations) |

## Features

- [Lead bot](features/lead-bot.md) (every computer's own bot: on top, checks in, speaks first on calls)
- [Chat messages](features/chat-messages.md)
- [Folder trust](features/folder-trust.md) (an agent that refuses an untrusted folder, Cursor: the card that asks, and what is remembered)
- [Group chats and replies](features/groups-and-replies.md)
- [Conversations](features/conversations.md): every exchange between two sessions (two bots, a bot and its thread, two threads, an outside party): side sessions held to one level, conclusions handed home, round limits as guidance, one capsule on every client
- [Bot-to-bot collaboration](features/bot-collaboration.md)
- [codync-network](features/codync-network.md) (your computers' network: bots message bots on the user's other computers)
- [Remote computers](features/remote-computers.md) (a bot works in a folder, a shell and on the screen of another of the user's computers; calls between hosts, grants)
- [Cloud assistants](features/cloud-assistants.md) (ChatGPT, Claude and others message the bots through the Codync connector)
- [MCP access](features/mcp-access.md) (outside apps start and follow threads, run routines and workflows, at a level the user picks)
- [codync-network and cloud assistants: design](design/codync-network.md) (why iroh, connectors and relays, trust, addresses, quiet letters, the connector's choices, next steps)
- [Context and memory](features/context-and-memory.md)
- [Usage limits](features/usage-limits.md) (which agents show, how each one is read, and which can't be; the rule for brakes: off by default, in the bot's Limits section, adjustable; every brake listed)
- [Thread communication](design/thread-communication.md) (when threads need to talk, why not codync-network or the agents' own messaging, research and sources)
- [Bot memory and compaction](design/bot-memory.md) (design; storage, gate, dreaming and compaction built)
- [Bot memory research](design/bot-memory-research.md) (files vs. database, embeddings, open-source systems, harness instructions)
- [Bot workspaces](features/bot-workspaces.md)
- [Project agent settings in the chat](features/project-agent-settings.md)
- [Bot import](features/bot-import.md) (agents from a Grok Bot export file become bots)
- [codync-agent](features/codync-agent.md) (the crate that knows the coding agents: which are supported and how each is found, installed, started, signed in, driven over ACP and read for usage; known limits)
- [Codync sandbox](features/codync-sandbox.md) (the OS sandbox around an agent's process tree, built: the `codync-sandbox` crate on macOS (Seatbelt), Linux (bubblewrap, else Landlock) and Windows (MXC), plan threads and `/side` read only, outside apps' threads below Allow, and each bot's Sandbox setting with its folders and network; not the worktree dev sandbox)
- [Login profiles](features/login-profiles.md) (more than one login per agent, by account or API key; each bot picks its own)
- [Agent fallbacks](features/agent-fallback.md) (the next agent carries a turn on when the bot's own runs out of usage)
- [Routines](features/routines.md)
- [Work: tasks and threads](features/work.md) (a bot puts long work in its event box as tasks, its threads take them, and the chat stays free to answer; plan: [plans/event-box.md](plans/event-box.md))
- [Follow-ups](features/follow-ups.md) (a bot sets itself one later turn in its chat, to look at something again)
- [Dev servers](features/dev-servers.md) (programs a bot keeps running: the host runs them, every client shows their port)
- [Workflows](features/workflows.md) and their [spec](design/workflows.md) (canvas graph and script)
- [Voice calls](features/voice-call.md)
- [iOS Shortcuts](features/ios-shortcuts.md)
- [File attachments](features/file-attachments.md)
- [Share to a bot](features/share-to-bot.md) (other apps' share sheets send text, links and files to a bot, on iPhone and Android)
- [Artifacts and the Library](features/artifacts.md)
- [Remote screen](features/remote-screen.md) and [computer use](features/computer-use.md)
- [Computer identity and list ordering](features/computer-order.md)
- [Notch island (desktop)](features/notch-island.md)
- [Extensions and agent setup](features/marketplace.md)
- [Connector setup and credentials](features/connector-credentials.md)
- [Usage analytics and error tracking](features/analytics.md)
- [Rewind](features/rewind.md) (take a chat back to one of the user's messages; Double Esc)
- [Custom bot icons](features/custom-icons.md)
- [Rating invitations](features/review-invitation.md) (the phone asks its store for a review after the fifth prompt)
- [What's new](features/whats-new.md) (an important release's highlights, once after updating to it)
- [Widgets, Live Activities and onboarding](design/mobile-widgets.md)
- [Notifications and background Live Activity updates](design/push-and-live-activity.md)

## Plans

- [Cloud review and CI automation](plans/review-and-ci-flow.md) (review on the pull request, Cloudflare deploys and release follow-up from CI; in progress)
- [Review flow retrospective](plans/review-retro-2026-12-27.md) (what to measure on 2026-12-27, how, and the decisions it revisits)
- [Personal agent: daily and project work](plans/personal-agent-experience.md) (the roadmap's first milestone; in progress) and [bots, projects and threads](plans/bots-projects-threads.md) (built; open questions left)
- [Learning from DeepSeek's Super-agent](plans/superagent-lessons.md) (built except §2; §4 built, then reverted)
- [Learning from LoopForge](plans/loopforge-lessons.md) (what a team delivery workbench does, what Codync already covers, and which mechanisms are worth taking; proposed)
- [Idle stop and the prompt cache](plans/idle-and-prompt-cache.md) (partly built)
- [Warm patch and rebase](plans/cold-rebase.md) (changes reach a warm session as notes appended to its next message; one rebase, the agent's own compaction with the latest instructions and MCP servers, folds them in at the first moment the bot is at rest with something to fold and its cache about to expire or gone; the cache's TTL read per turn; built)
- [Host handoff state](plans/host-handoff-state.md) (the database as the source of truth for what a restarted host takes over: every in-memory field classified, approval cards as stored actions, a kill-and-restart harness; approved, phases 0, 1 and 2 built)
- [Auto agent routing](plans/agent-auto-routing.md) (a decision model picks, per message, the first agent in the user's order that can handle it; a superset of fallbacks; decided, not built)
- [Codync sandbox: plan](plans/codync-sandbox.md) (what isn't built: outside sources at every level; the per-bot Sandbox field, its writable folders (3a) and network allowlist proxy (3b) are; every decision, decided and open, in one list; spikes; parked items), with [how Codex, Gemini CLI and Antigravity sandbox their agents](plans/codync-sandbox-upstream.md) (per command or the whole agent, and what it means for the Bot Sandbox's network allowlist; research)
- [Unified conversations](plans/unified-conversations.md) (groups, bots and threads talk through one mechanism, in five rules: forks talk, one open round per page, `send_message` wakes whom it names, results go back to where they were started, one record per round; approved, not built)
- [Plan threads](plans/plan-threads.md) (a read-only thread that plans with the user and keeps the plan, turned into a working thread when the user agrees; built)
- [Thread lifecycle and mailbox](plans/thread-lifecycle-and-mailbox.md) (a thread's phases from queued to archive, and a durable inbox/outbox between a thread and its chat; proposed)
- [Bot messaging limits](plans/bot-messaging-limits.md) (what the `send_message` slots, hops and usage guard each protect against; slots bound only requests waiting to start, built; the rest proposed)
- [Roster sections](plans/roster-sections.md) (user-made sections in the bot roster)
- [Cloud assistants on the Network](plans/cloud-assistant-addresses.md) (addresses and mailboxes; A to C built, D waits) and [requests from other computers: what's left](plans/network-request-trust.md)
- [Working on other computers, and groups across computers](plans/remote-computers-and-groups.md) (a bot works in folders, a shell and on the screen of the user's other computers through one `remote` MCP server over codync-network, granted per bot on the remote; groups whose members are on several computers; proposed)
- [Trust domains](plans/trust-domains.md) (no checks on this computer; a message from an outside app is handled in a turn held to the lower of its level and the recipient's mode; app-to-app rules; planned)
- [Sandbox for outside sources](plans/external-sandbox.md) (the outside-source part of the sandbox plan: how an outside app's, session's, assistant's or computer's turn runs where the sandbox is on; its decisions are in the plan's list; planned)
- [Require sign-in](plans/require-sign-in.md) (built; [optional sign-in](plans/optional-sign-in.md) changed it)
- [Optional sign-in](plans/optional-sign-in.md) (signed-out phones, computers in no account, the relay only within an account; built, the rollout steps remain)
- [Windows remote screen](plans/windows-remote-screen.md) (a screen helper for Windows; planned)
- [Computer use and remote screen, split](plans/computer-use-split.md) (bots' computer control in a `codync-computer` crate, remote screen in optional helpers, the screen.sock protocol as shared fixtures, per-computer capabilities; built)
- [Android parity and acceptance](plans/android-app.md)
- [Event box](plans/event-box.md) (a bot's long work as tasks in a box, taken by a bounded number of its threads; built, stage by stage)
- [codync-network and cloud assistants: what's left](plans/codync-network-next.md) (network screens in every app, access rules, Codync's own relays, and the rest, in build order)
- [Agent sessions](plans/agent-sessions.md) (per coding agent: where its session id, title and busy state come from, its hooks, plugins and MCP config; research for a Network mailbox per session)
- [Harness memory](plans/harness-memory.md) (the switch that keeps a harness's own memory on, and the one that turns Codync's off beside it)
- [Error tracking detail](plans/error-tracking-detail.md) (symbolicated iPhone crashes and sessions, built; consented problem reports, proposed)
- [Voice calls owned by the host](plans/voice-architecture.md) (shipped), with the [voice call transcripts](plans/voice-call-transcripts.md) it superseded and [CallKit](plans/callkit.md) (built, then taken out)
- [Threads, kept for the team plan](plans/threads-for-teams.md) (reply threads removed in 2.20.1; what they were)
- [UI and device access follow-up, 2026-10-22](plans/2026-10-22-ui-and-device-access.md) (a dated task ledger)
- [Web client](plans/web-client.md) (Codync in a browser: the desktop renderer with a browser bridge, every computer over the relay's encrypted channel, at app.codync.dev; proposed)
- [Cloud agent infra](plans/cloud-agent-infra.md) (the roadmap's cloud track: coding agents in the cloud as dependable as on the user's computer; proposed)
- [Codync Cloud](plans/codync-cloud.md) (a cloud computer Codync runs on the user's own cloud provider account, Boat, InstaBox or E2B, bring your own cloud; phase 1 built), its [provider survey](plans/codync-cloud-providers.md), [Boat trial log](plans/codync-cloud-boat-trial.md) and a not-adopted alternative for [updates](plans/codync-cloud-updates.md)

## Investigations

Production signals (PostHog errors, failed turns) traced to a root cause, newest first. Dated
records: the fixes they name have shipped or are listed as open.

- [PostHog error triage, 2026-11-03](investigations/posthog-errors-2026-11-03.md): Android crash on a dropped connection, blank desktop windows, iPhone voice call crash
- [Claude reported signed in on Windows while signed out, 2026-10-20](investigations/windows-claude-sign-in-2026-10-20.md)
- [PostHog error triage, 2026-10-19](investigations/posthog-errors-2026-10-19.md): host panics, desktop and iPhone crashes, failed Claude turns
- [npm agents failing to start on Windows, 2026-10-14](investigations/windows-npm-agents-2026-10-14.md)

## Documentation layout

```text
docs/
├── README.md                  # Navigation and maintenance rules
├── roadmap.md                 # Product direction and stages
├── architecture/              # Current boundaries, data flow and file ownership
├── features/                  # Current behavior and implementation entry points
├── design/                    # UI rules, system integration and design write-ups for larger features
│   └── reference/             # Reference screenshots the designs follow
├── guides/                    # Build, configuration, testing and deployment steps
├── reference/                 # Wire contracts, shared executable fixtures, adapter workarounds
│   └── fixtures/
├── plans/                     # Plans: planned, in progress, or kept as the record of what was built
├── investigations/            # Dated root-cause records of production errors
├── upstream-agents/           # Upstream agent bugs, one page per agent (index: upstream-agents/README.md)
├── reviews/                   # Frozen review evidence (screenshots); new evidence is uploaded to the PR description (guides/after-code-change.md#screenshots)
├── images/                    # README and doc figures
├── archive/                   # Dated plans/audits; never current instructions
└── screenshots/               # Existing README images (frozen: new README and doc figures go in images/; review evidence goes in the PR description)
```

Service-local entry points remain in [cloud/README.md](../cloud/README.md) and [relay/README.md](../relay/README.md). Development rules are in [AGENTS.md](../AGENTS.md), which both Codex and Claude Code read, and in the `AGENTS.md` of `host/`, `apps/`, `cloud/` and `web/` for that part; the repository has no `CLAUDE.md`.

## Maintaining these docs

1. Describe implemented behavior in the present tense. Label proposals and unverified deployment steps explicitly.
2. Keep one authoritative explanation per topic; link to it from related pages. Link to source for schemas and public APIs instead of copying entire definitions that drift.
3. Use lowercase, kebab-case filenames and relative links. Source paths written in backticks are relative to the repository root.
4. When moving a document, update inbound links, code comments, test fixture imports and CI path filters in the same change.
5. Check local links and run the affected fixture tests. Keep generated images/build logs under `build/` or a temporary directory, outside the documentation tree.
6. Record verification scope and limitations. Do not turn an old test report or historical audit into a current passing status.

[Archived plans and audits](archive/README.md) retain earlier decisions and review context. Their original dates, line numbers and proposed APIs are historical.
