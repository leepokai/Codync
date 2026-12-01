# Codync documentation

Current documentation describes the checked-out implementation. Index last checked against the tree: **2026-10-19**.
Source review, a passing build, local integration tests and production acceptance are different checks; a feature documented here is not a claim that its deployed service has been verified.

## Start here

| Task | Read |
|---|---|
| Find a module or decide where a file belongs | [File structure](architecture/file-structure.md) |
| Understand clients, host, cloud and data ownership | [Architecture](architecture/overview.md), [conversation runtime](architecture/conversation-runtime.md) |
| Understand how a bot's chat, threads, event box, seats, locks and reports fit together | [Bots, threads and work](architecture/conversation-runtime.md#bots-threads-and-work), then [work](features/work.md) |
| Work on the macOS, Linux and Windows desktop app (Electron) | [Desktop app](architecture/desktop-app.md), [desktop styles](guides/desktop-styles.md) |
| Build, install, restart and run checks | [Development](guides/development.md), [Codync Dev beside production](guides/dev-app.md) |
| Write or refactor code in any module | [Clean code](guides/clean-code.md) |
| Change something users see or do (keep the codync.dev manual current) | [User docs](guides/user-docs.md) |
| Change an iPhone or desktop screen or button | [UI conventions](design/ui-conventions.md) |
| Decide how something looks (color, type, spacing, cards) | [Visual language](design/visual-language.md) |
| Change the composer | [Composer behavior and checks](guides/composer.md) |
| Ship app and host updates | [Updates](guides/updates.md), [client and host compatibility](reference/compatibility.md) |
| Add, rotate or remove a key or secret | [Secrets](reference/secrets.md) |
| Plan and build Android | [Android plan](plans/android-app.md), [Android status](../apps/android/README.md) |
| Test a phone over Cloudflare instead of LAN, or a `cloud/` change on a local Worker | [Cloudflare testing](guides/cloudflare-testing.md) |
| Test cloud computers (Codync Cloud), isolated per worktree or on the persistent Dev | [Cloud computer testing](guides/cloud-computer-testing.md) |
| Configure dev/main or deploy the services | [Environments and deployment](guides/environments-and-deployment.md) |
| Run the host on a Linux server or cloud VM | [Linux servers](guides/linux-servers.md) |
| Reproduce or check something on Windows (UTM VM) | [Windows testing](guides/windows-testing.md) |
| Test on a real second computer (build and install Codync Dev on the Mac mini) | [Mac mini testing](guides/mac-mini-testing.md) |
| Test codync-network locally (crate tests and two daemons, Mac and Lima VM) | [codync-network testing](guides/codync-network-testing.md) |
| Triage issues and PRs against the roadmap | [Roadmap maintenance](guides/roadmap-maintenance.md) |
| Set up accounts, approvals or desktop SSH | [Accounts and SSH](guides/accounts-and-ssh.md) |
| Check connectors against live services | [Connector verification](guides/connector-verification.md) |
| Change what bots on other computers may do here (codync-network rules) | [codync-network](features/codync-network.md#ceilings-auto-and-ask), [network request risks](reference/network-request-risks.md) |
| Change transport or cryptography | [Remote protocol](reference/remote-relay.md) and [shared vectors](reference/fixtures/README.md) |
| Review an issue or pull request | [Issue and PR review](guides/issue-pr-review.md) (the `review-issue-pr` workflow) and its [security check](guides/security-check.md) |
| Record or patch around an agent's bug, or check whether upstream fixed one | [Upstream agent bugs](upstream-agents/README.md) (one page per agent) |
| Look into errors or failed turns users hit | [Usage analytics](features/analytics.md), [iPhone crash tracing](guides/iphone-crash-tracing.md), [investigations](#investigations) |

## Features

- [Lead bot](features/lead-bot.md) (every computer's own bot: on top, checks in, speaks first on calls)
- [Chat messages](features/chat-messages.md)
- [Group chats and replies](features/groups-and-replies.md)
- [Bot-to-bot collaboration](features/bot-collaboration.md)
- [codync-network](features/codync-network.md) (your computers' network: bots message bots on the user's other computers)
- [Cloud assistants](features/cloud-assistants.md) (ChatGPT, Claude and others message the bots through the Codync connector)
- [MCP access](features/mcp-access.md) (outside apps start and follow threads, run routines and workflows, at a level the user picks)
- [codync-network and cloud assistants: design](design/codync-network.md) (why iroh, connectors and relays, trust, addresses, quiet letters, the connector's choices, next steps)
- [Context and memory](features/context-and-memory.md)
- [Usage limits](features/usage-limits.md) (which agents show, how each one is read, and which can't be)
- [Bot memory and compaction](design/bot-memory.md) (design; storage, gate and dreaming built, compaction to come)
- [Bot memory research](design/bot-memory-research.md) (files vs. database, embeddings, open-source systems, harness instructions)
- [Bot workspaces](features/bot-workspaces.md)
- [Project agent settings in the chat](features/project-agent-settings.md)
- [Bot import](features/bot-import.md) (agents from a Grok Bot export file become bots)
- [codync-agent](features/codync-agent.md) (the crate that knows the coding agents: which are supported and how each is found, installed, started, signed in, driven over ACP and read for usage; known limits)
- [Login profiles](features/login-profiles.md) (more than one login per agent, by account or API key; each bot picks its own)
- [Bot Manager](features/bot-manager.md) (one agent, model and settings applied to many bots at once, plus bulk pause and resume, desktop)
- [Agent fallbacks](features/agent-fallback.md) (the next agent carries a turn on when the bot's own runs out of usage)
- [Routines](features/routines.md)
- [Work: tasks and threads](features/work.md) (a bot puts long work in its event box as tasks, its threads take them, and the chat stays free to answer; plan: [plans/event-box.md](plans/event-box.md))
- [Follow-ups](features/follow-ups.md) (a bot sets itself one later turn in its chat, to look at something again)
- [Dev servers](features/dev-servers.md) (programs a bot keeps running: the host runs them, every client shows their port)
- [Workflows](features/workflows.md)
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
- [What's new](features/whats-new.md) (an important release's highlights, once after updating to it)
- [Widgets, Live Activities and onboarding](design/mobile-widgets.md)
- [Notifications and background Live Activity updates](design/push-and-live-activity.md)

## Plans

- [Optional sign-in](plans/optional-sign-in.md) (signed-out phones, computers in no account, the relay only within an account; built, the rollout steps remain)
- [Windows remote screen](plans/windows-remote-screen.md) (a screen helper for Windows; planned)
- [Android parity and acceptance](plans/android-app.md)
- [Event box](plans/event-box.md) (a bot's long work as tasks in a box, taken by a bounded number of its threads; built, stage by stage)
- [codync-network and cloud assistants: what's left](plans/codync-network-next.md) (network screens in every app, access rules, Codync's own relays, and the rest, in build order)
- [Agent sessions](plans/agent-sessions.md) (per coding agent: where its session id, title and busy state come from, its hooks, plugins and MCP config; research for a Network mailbox per session)
- [Harness memory](plans/harness-memory.md) (the switch that keeps a harness's own memory on; a choice of it instead of Codync's, planned)
- [Error tracking detail](plans/error-tracking-detail.md) (symbolicated iPhone crashes and sessions, built; consented problem reports, proposed)
- [Codync Cloud](plans/codync-cloud.md) (a cloud computer Codync runs on the user's own cloud provider account, Boat or InstaBox, bring your own cloud; phase 1 built), its [provider survey](plans/codync-cloud-providers.md), [Boat trial log](plans/codync-cloud-boat-trial.md) and a not-adopted alternative for [updates](plans/codync-cloud-updates.md)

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
├── architecture/              # Current boundaries, data flow and file ownership
├── features/                  # Current behavior and implementation entry points
├── design/                    # UI rules, system integration and design write-ups for larger features
│   └── reference/             # Reference screenshots the designs follow
├── guides/                    # Build, configuration, testing and deployment steps
├── reference/                 # Wire contracts, shared executable fixtures, adapter workarounds
│   └── fixtures/
├── plans/                     # Work planned or in progress, not released yet
├── investigations/            # Dated root-cause records of production errors
├── archive/                   # Dated plans/audits; never current instructions
└── screenshots/               # Existing README images (frozen: new README and doc figures go in images/; review evidence goes in the PR description)
```

Service-local entry points remain in [cloud/README.md](../cloud/README.md) and [relay/README.md](../relay/README.md). Repository-wide development rules remain in [AGENTS.md](../AGENTS.md) and [CLAUDE.md](../CLAUDE.md).

## Maintaining these docs

1. Describe implemented behavior in the present tense. Label proposals and unverified deployment steps explicitly.
2. Keep one authoritative explanation per topic; link to it from related pages. Link to source for schemas and public APIs instead of copying entire definitions that drift.
3. Use lowercase, kebab-case filenames and relative links. Source paths written in backticks are relative to the repository root.
4. When moving a document, update inbound links, code comments, test fixture imports and CI path filters in the same change.
5. Check local links and run the affected fixture tests. Keep generated images/build logs under `build/` or a temporary directory, outside the documentation tree.
6. Record verification scope and limitations. Do not turn an old test report or historical audit into a current passing status.

[Archived plans and audits](archive/README.md) retain earlier decisions and review context. Their original dates, line numbers and proposed APIs are historical.
