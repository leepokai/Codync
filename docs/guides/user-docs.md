---
description: Read before you change the user manual, when a change makes one of its pages wrong, or when repo-lint's manual-map or manual-behind fails.
---

# User manual (codync.dev/docs)

The website has a user manual for people who use Codync: what a bot is, how to set one up, what it can do.
It lives in the site (`web/`): one MDX file per page in `web/content/docs/<slug>.mdx`, the sidebar order and each page's title and
description in `web/app/docs/pages.ts`, the pages' typography in `web/mdx-components.tsx`. The docs in this folder stay the
contributor's reference; the manual says the same things for users.

## Contents

- [Keep it current](#keep-it-current)
- [Pages and their sources](#pages-and-their-sources)
- [The check](#the-check)
- [Writing rules](#writing-rules)

## Keep it current

A change a user can see or do differently updates the manual page that covers it, in the same change, like any
other doc it makes stale: a new or renamed setting, button, command or flow, a new agent, a changed limit or
number, a new privacy-relevant data flow. Add a page (file plus its `pages.ts` entry) when a feature fits none.
The [after-code-change](after-code-change.md) workflow's last step, Docs, does this
for every change it runs on, other people's PRs included, and writes in plain words the limits its walk and reviews
confirmed that users meet (never an unverified one). [CI holds it](#the-check): a pull request that changes what a
feature page says changes a manual page too, or says why not.
The site deploys `main` to codync.dev and `dev` to a preview, so the manual goes live with the release that ships
the change.

For AI answer engines the site also serves `/llms.txt` and `/llms-full.txt` (`web/app/llms.ts`): the hand-written
facts in `web/app/llms-intro.md`, then every page listed from `pages.ts`, `agents.ts` and `rivals.ts`, and in the
full file every manual page's MDX. A new page shows up there by itself; a changed key fact (price, platforms,
clients) also updates `llms-intro.md`. Each page's canonical URL and `og:url` come from `canonical()` in `web/app/site.ts`.

## Pages and their sources

*Docs* are the pages a manual page follows: when one of them says something else, [the check](#the-check) asks for the
manual page. A link with a `#section` follows that section alone, and a detail page (`features/work/<topic>.md`) goes by
its overview's rows until it has one of its own, which then counts alone. *Also read* helps whoever writes the page; no
check reads it. A new page in `docs/features/` gets its place here, in the *Docs* of the manual page that tells users the
same, or a reason in the [table below](#feature-pages-the-manual-leaves-out).

| Page | Covers | Docs | Also read |
| --- | --- | --- | --- |
| `getting-started` | Install, pair, first bot, the app's language | [lead bot](../features/lead-bot.md) | `README.md`, [updates](updates.md), [interface languages](localization.md), [menu bar icon](../architecture/desktop-app/menu-bar-icon.md), [dev app](dev-app.md) for names only |
| `bots` | Creating, settings, workspaces, hiding, permissions, sandbox, limits, summarizing, new session, importing from Grok Bot | [lead bot](../features/lead-bot.md), [bot workspaces](../features/bot-workspaces.md), [bot import](../features/bot-import.md), [custom icons](../features/custom-icons.md), [order of computers and bots](../features/computer-order.md), [project agent settings](../features/project-agent-settings.md), [agent modes](../features/marketplace.md#agent-modes), [models of several providers](../features/marketplace.md#models-of-several-providers), [sandbox](../features/codync-sandbox.md), [Limits](../features/usage-limits.md#the-limits-section), [context and memory](../features/context-and-memory.md) | [conversation runtime](../architecture/conversation-runtime.md) |
| `working-folders` | A bot's folder, where threads work, the worktrees Codync makes and leaves, bringing a branch in, working without a git repository or without git, installing git | [worktrees](../features/work.md#worktrees), [filling a new one](../features/work/filling-worktrees.md), [worktrees inside one](../features/work/nested-worktrees.md), [bot workspaces](../features/bot-workspaces.md) | `host/src/chat/work/worktree.rs`, `host/src/chat/work/nested.rs`, `host/src/chat/work/fill.rs`, `host/src/git.rs` |
| `agents` | Known agents, registry, custom command, Extensions, sign-in, login profiles, models, usage limits | [extensions](../features/marketplace.md), [login profiles](../features/login-profiles.md), [usage limits](../features/usage-limits.md), [folder trust](../features/folder-trust.md), [supported agents](../features/codync-agent.md#supported-agents) | `host/crates/agent/src/backends.rs` |
| `conversations` | Messages, files, approval cards, threads, stop, rewind, replies, reactions, commands, follow-ups, fresh conversations, notifications, sending from a script (`codync-host send`) or another app, the right-click menu of the desktop's text boxes and terminals, the desktop notch island | [chat messages](../features/chat-messages.md), [work](../features/work.md), [a new thread](../design/ui-conventions/new-thread.md), [plan threads](../features/plan-threads.md), [switching modes mid-turn](../features/mode-switch.md), [file attachments](../features/file-attachments.md), [replies](../features/groups-and-replies.md), [commands](../features/marketplace.md#commands), [rewind](../features/rewind.md), [follow-ups](../features/follow-ups.md), [context and memory](../features/context-and-memory.md), [a step's whole texts](../features/context-and-memory/whole-step-texts.md), [usage limits](../features/usage-limits.md), [share to a bot](../features/share-to-bot.md), [Shortcuts](../features/ios-shortcuts.md), [notch island](../features/notch-island.md), [notifications](../design/push-and-live-activity.md), [text fields' menu](../design/ui-conventions.md#text-fields-right-click-menu-desktop) | `README.md` (`codync-host send`) |
| `groups` | Group chats | [groups and replies](../features/groups-and-replies.md), [groups across computers](../features/groups-across-computers.md), [their files](../features/group-files.md) | — |
| `teamwork` | Bots messaging bots, their conversations, bots on your other computers, Manage the team | [bot collaboration](../features/bot-collaboration.md), [conversations](../features/conversations.md), [two bots' conversations](../features/groups-and-replies.md#two-bots-conversations), [codync-network](../features/codync-network.md), threads [talking to each other](../features/work.md#threads-talking-to-each-other) and [their messages](../features/work.md#original-messages-in-conversations) | — |
| `cloud-assistants` | The MCP connector for ChatGPT, Claude and other assistants: turning it on, adding it, what it can do, privacy | [cloud assistants](../features/cloud-assistants.md) | — |
| `mcp-access` | Letting coding agents and other apps start threads and run routines over MCP: levels, keys, limits | [MCP access](../features/mcp-access.md), [cloud assistants](../features/cloud-assistants.md), [access rules](../features/codync-network.md#access-rules), [threads talking to each other](../features/work.md#threads-talking-to-each-other) | — |
| `routines` | Schedules, webhooks, runs | [routines](../features/routines.md) | — |
| `workflows` | The canvas and step list, building by talking, runs, approvals, webhooks and schedules, versions, pins | [workflows](../features/workflows.md) | [workflows design](../design/workflows.md) |
| `dev-servers` | Programs a bot keeps running: starting, ports, stopping | [dev servers](../features/dev-servers.md) | — |
| `artifacts` | Artifacts, the Library | [artifacts](../features/artifacts.md) | — |
| `memory` | Layers, dreaming, the agent's own memory | [context and memory](../features/context-and-memory.md) | [bot memory](../design/bot-memory.md) |
| `connectors-and-skills` | MCP connectors, apps, skills | [connector credentials](../features/connector-credentials.md), [extensions](../features/marketplace.md) | — |
| `agent-fallbacks` | The fallback chain | [agent fallbacks](../features/agent-fallback.md), [a thread's](../features/work.md#fallbacks-and-sign-in) | — |
| `computer-use` | Remote screen, computer use, saved sign-ins | [remote screen](../features/remote-screen.md), [computer use](../features/computer-use.md), [website and app logins](../features/connector-credentials.md#website-and-app-logins) | — |
| `bot-browser` | A bot's own browser: turning it on, watching and taking over, what it keeps, what it can't do yet, safety, what Linux needs | [a bot's own browser](../features/bot-browser.md) | — |
| `other-computers` | A bot working on the user's other computers: grants, the Allow card, threads and the screen there | [remote computers](../features/remote-computers.md) | [plan](../archive/remote-computers-and-groups.md#the-design) A.3–A.9 |
| `voice` | Calls, dictation, engines and keys | [voice calls](../features/voice-call.md), [on-device speech](../features/on-device-speech.md), [Shortcuts](../features/ios-shortcuts.md) | — |
| `remote-access` | Relay, direct routes, pairing, accounts, reverse proxy, SSH computers | [accounts and SSH](accounts-and-ssh.md) | [remote protocol](../reference/remote-relay.md), [on one computer](../architecture/connections/on-one-computer.md) |
| `codync-cloud` | Cloud computers on the user's own Boat, InstaBox, E2B or boxd account: keys and what Codync does with them, create, add a machine already there, sleep and wake, its screen, rename, snapshots, delete, add to the network | [cloud computers' desktops](../features/remote-screen/cloud-computers.md), [Codync Cloud](../features/codync-cloud.md), [provider keys](../features/codync-cloud/provider-keys.md), [providers](../features/codync-cloud/providers.md), [boxd](../features/codync-cloud/boxd.md), [sleep and wake](../features/codync-cloud/sleep-and-wake.md), [agents and secrets](../features/codync-cloud/agents-and-secrets.md) | [cloud computer testing](cloud-computer-testing.md), `cloud/src/cloud-credentials.ts` |
| `linux-servers` | Headless install, reaching it, firewall, approvals | [Linux servers](linux-servers.md) | [on one computer](../architecture/connections/on-one-computer.md) |
| `windows-antivirus` | Security software stopping the Windows host or removing its startup entry: signs, what Codync installs and where, what to allow, the firewall prompt | — | `host/src/service/windows.rs`, `apps/desktop/electron-builder.yml`, [Windows testing](windows-testing.md) |
| `updates` | App and host updates, version mismatch, What's new, uninstall | [updates](updates.md), [cloud computer updates](../features/codync-cloud/updates.md), [What's new](../features/whats-new.md) | [compatibility](../reference/compatibility.md) |
| `troubleshooting` | What a user sees when something's wrong (host not running, computer status, pairing, version mismatch, agent start, Git, keychain, TLS, remote screen, a stuck bot) and the fix, linking to the page that covers each | — | The messages it quotes in `host/src` and the apps, and the pages it links |
| `privacy` | What stays on the computer, what Codync's services see, analytics, rating invitations | [analytics rules](../features/analytics.md#rules), [turning analytics off](../features/analytics.md#turning-it-off), [rating invitation](../features/review-invitation.md), [a step's whole texts](../features/context-and-memory/whole-step-texts.md) | [remote protocol](../reference/remote-relay.md); keep it consistent with the policy page `web/app/privacy/page.tsx` |

### Feature pages the manual leaves out

| Page | Why users needn't read about it |
| --- | --- |
| [codync-agent](../features/codync-agent.md) | All but *Supported agents*, which `agents` follows: the reference of the agent crate, for contributors. What users see of it has pages of its own above (extensions, login profiles, usage limits) |
| [analytics](../features/analytics.md) | All but *Rules* and *Turning it off*, which `privacy` follows: how contributors add, name and check events |

## The check

*Repository lint* (`tools/repo-lint.mjs`, its part in `tools/user-docs.mjs`) reads the two tables above:

- **`manual-map`**, on every run: each manual page has a row, each page of `docs/features/` is followed or left out with a
  reason, and nothing the tables name is gone.
- **`manual-behind`**, on a pull request into `dev` (or into [the part before it](after-code-change/splitting.md#a-chain-of-pull-requests)): it changes what a followed page says, and none of the manual pages that
  follow it. Each docs page is asked about by itself. The finding names it, the sections and the manual pages to read: the
  whole page, against everything the pull request changes. The sentence that differs only says where to look (#1535, as
  first opened, changed one label the manual had right already, and left the same manual page describing a row it had
  replaced). Then either
  - change one of those manual pages, in the same pull request; or
  - when nothing in them has to change (it says so already, the change is internal, a typo), write that on a line of its own
    under *Notes* in the description: `Manual: N/A: <what changed, and why users needn't read about it>`. An empty
    reason, `N/A`, a single word or that `<…>` left as it stands doesn't count. The one line answers for every page the
    finding names. Write it as you open the pull request: Claude reviews a pull request only once, when it opens. Saving the
    description later runs the check again, without a push.

  `node tools/repo-lint.mjs` in the worktree says it before the pull request does, and fails nothing there.

A change is a sentence that is new, reworded or gone. Text moved to another docs page, lines wrapped again, a link's new
target and a code block are none; nor is anything under a heading for contributors: *Contents*, *Code*, *Wire*, *Data
model*, *How it is built*, *Validation*, or any with the word *analytics*, *telemetry*, *test*, *tests*, *testing* or
*verification* in it. Text moved out of `docs/plans/` is one: a plan describes what isn't there yet.

It can't see a change that touches no docs page, another sentence or a second manual page that needed the change too,
what users meet under one of those headings (a section named *Test stack* counts as one), whether the reason given is
true (reviewers judge that), or news for a manual page whose *Docs* is "—".

**Why one manual page for each docs page.** Over the 400 pull requests merged into `dev` up to 2026-12-23, 173 changed what
a followed page says, and 15 of them had left the manual behind. Asked for one manual page for each docs page, the check
stops 96 and catches 14 of the 15. Satisfied by any one manual page in the pull request it stops 70 and catches 11; asked
for every manual page that follows, it stops 125 and catches all 15.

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
