---
description: Read before you change the user manual, or when a change makes one of its pages wrong.
---

# User manual (codync.dev/docs)

The website has a user manual for people who use Codync: what a bot is, how to set one up, what it can do.
It lives in the site (`web/`): one MDX file per page in `web/content/docs/<slug>.mdx`, the sidebar order and each page's title and
description in `web/app/docs/pages.ts`, the pages' typography in `web/mdx-components.tsx`. The docs in this folder stay the
contributor's reference; the manual says the same things for users.

## Keep it current

A change a user can see or do differently updates the manual page that covers it, in the same change, like any
other doc it makes stale: a new or renamed setting, button, command or flow, a new agent, a changed limit or
number, a new privacy-relevant data flow. Add a page (file plus its `pages.ts` entry) when a feature fits none.
The [after-code-change](after-code-change.md) workflow's last step, Docs, does this
for every change it runs on, other people's PRs included, and writes in plain words the limits its walk and reviews
confirmed that users meet (never an unverified one).
The site deploys `main` to codync.dev and `dev` to a preview, so the manual goes live with the release that ships
the change.

For AI answer engines the site also serves `/llms.txt` and `/llms-full.txt` (`web/app/llms.ts`): the hand-written
facts in `web/app/llms-intro.md`, then every page listed from `pages.ts`, `agents.ts` and `rivals.ts`, and in the
full file every manual page's MDX. A new page shows up there by itself; a changed key fact (price, platforms,
clients) also updates `llms-intro.md`. Each page's canonical URL and `og:url` come from `canonical()` in `web/app/site.ts`.

## Pages and their sources

| Page | Covers | Sources |
| --- | --- | --- |
| `getting-started` | Install, pair, first bot | `README.md`, [updates](updates.md), [dev app](dev-app.md) for names only |
| `bots` | Creating, settings, workspaces, hiding, permissions, new session, importing from Grok Bot | [bot workspaces](../features/bot-workspaces.md), [conversation runtime](../architecture/conversation-runtime.md), [bot import](../features/bot-import.md) |
| `working-folders` | A bot's folder, where threads work, the worktrees Codync makes and leaves, bringing a branch in, working without a git repository or without git, installing git | [work](../features/work.md#worktrees), `host/src/chat/work/worktree.rs`, `host/src/git.rs` |
| `agents` | Known agents, registry, custom command, Extensions, sign-in, models | [extensions](../features/marketplace.md), `host/crates/agent/src/backends.rs` |
| `conversations` | Messages, files, approval cards, threads, stop, replies, reactions, commands, fresh conversations, notifications, sending from a script (`codync-host send`), the right-click menu of the desktop's text boxes, the desktop notch island | `README.md` (`codync-host send`), [chat messages](../features/chat-messages.md), [work](../features/work.md), [file attachments](../features/file-attachments.md), [context and memory](../features/context-and-memory.md), [notifications](../design/push-and-live-activity.md), [text fields' menu](../design/ui-conventions.md#text-fields-right-click-menu-desktop), [notch island](../features/notch-island.md) |
| `groups` | Group chats | [groups and replies](../features/groups-and-replies.md) |
| `teamwork` | Bots messaging bots, bots on your other computers, Manage the team | [bot collaboration](../features/bot-collaboration.md), [codync-network](../features/codync-network.md) |
| `cloud-assistants` | The MCP connector for ChatGPT, Claude and other assistants: turning it on, adding it, what it can do, privacy | [cloud assistants](../features/cloud-assistants.md) |
| `mcp-access` | Letting coding agents and other apps start threads and run routines over MCP: levels, keys, limits | [MCP access](../features/mcp-access.md), [cloud assistants](../features/cloud-assistants.md) |
| `routines` | Schedules, webhooks, runs | [routines](../features/routines.md) |
| `workflows` | The canvas and step list, building by talking, runs, approvals, webhooks and schedules, versions, pins | [workflows](../features/workflows.md), [workflows design](../design/workflows.md) |
| `dev-servers` | Programs a bot keeps running: starting, ports, stopping | [dev servers](../features/dev-servers.md) |
| `artifacts` | Artifacts, the Library | [artifacts](../features/artifacts.md) |
| `memory` | Layers, dreaming, the agent's own memory | [context and memory](../features/context-and-memory.md), [bot memory](../design/bot-memory.md) |
| `connectors-and-skills` | MCP connectors, apps, skills | [connector credentials](../features/connector-credentials.md), [extensions](../features/marketplace.md) |
| `agent-fallbacks` | The fallback chain | [agent fallbacks](../features/agent-fallback.md) |
| `computer-use` | Remote screen, computer use | [remote screen](../features/remote-screen.md), [computer use](../features/computer-use.md) |
| `other-computers` | A bot working on the user's other computers: grants, the Allow card, threads and the screen there | [remote computers](../features/remote-computers.md), [plan](../plans/remote-computers-and-groups.md) A.3–A.9 |
| `voice` | Calls, dictation, engines and keys | [voice calls](../features/voice-call.md) |
| `remote-access` | Relay, direct routes, pairing, accounts, reverse proxy, SSH computers | [remote protocol](../reference/remote-relay.md), [accounts and SSH](accounts-and-ssh.md) |
| `codync-cloud` | Cloud computers on the user's own Boat, InstaBox or E2B account: keys and what Codync does with them, create, add a machine already there, sleep and wake, rename, snapshots, delete, add to the network | [Codync Cloud](../plans/codync-cloud.md), [cloud computer testing](cloud-computer-testing.md), `cloud/src/cloud-credentials.ts` |
| `linux-servers` | Headless install, reaching it, firewall, approvals | [Linux servers](linux-servers.md) |
| `windows-antivirus` | Security software stopping the Windows host or removing its startup entry: signs, what Codync installs and where, what to allow, the firewall prompt | `host/src/service/windows.rs`, `apps/desktop/electron-builder.yml`, [Windows testing](windows-testing.md) |
| `updates` | App and host updates, version mismatch, uninstall | [updates](updates.md), [compatibility](../reference/compatibility.md) |
| `troubleshooting` | What a user sees when something's wrong (host not running, computer status, pairing, version mismatch, agent start, Git, keychain, TLS, remote screen, a stuck bot) and the fix, linking to the page that covers each | The messages it quotes in `host/src` and the apps, and the pages it links |
| `privacy` | What stays on the computer, what Codync's services see, analytics | [analytics](../features/analytics.md), [remote protocol](../reference/remote-relay.md); keep it consistent with the policy page `web/app/privacy/page.tsx` |

## Writing rules

- English only. Plain, short sentences in the second person. Name things the way the apps show them (the bot's
  settings, **Manage the team**), with the real English UI labels in bold; no source paths, type or method names
  unless the reader types them (a CLI command, an environment variable).
- Where the apps differ, say how in each, briefly: **iPhone**, **Android** (or **iPhone and Android** when they match), **Desktop**, **Terminal UI**.
- Describe the current release only. Leave out Codync 1.x, products the UI
  was modeled on, roadmap and internal investigations.
- Every claim is checkable against the code or a doc above. Numbers and limits are written as the code has them.
  Security guidance (what the relay sees, loopback-only API, reverse-proxy rules) is exact.
- MDX: the page's title (its `#` heading) and description live in `pages.ts`, so the file holds only `##` and `###`
  sections, lists and small tables, no images or components. A fenced block marked `answers` is drawn as a picture of
  who answers in a group (its lines: `web/app/components/who-answers.tsx`) and stays text for AI engines. Never a bare
  `<`, `{` or `}` in prose: put code, paths and placeholders in backticks. Link pages as `/docs/<slug>`, sections as
  `/docs/<slug>#<heading-id>`.
- Check: in `web/`, `npm run check:docs` (CI runs it on every PR) compiles every page, flags any `{…}`
  expression in prose, and checks that every `/docs` link and `#anchor` lands on an existing page and heading; `npm run build` must pass too.
