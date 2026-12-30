---
description: Read before adding a Browser page that manages bot sessions across computers or sharing a private preview address with a bot.
status: built
updated: 2026-12-30
---

# Browser sessions across computers

**Now:** [Browser sessions](../features/bot-browser.md) describes controls, isolation and recovery.

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Boundary today](#boundary-today)
- [Inspecting one session](#inspecting-one-session)
- [Management inside the app](#management-inside-the-app)
- [From the list to the page](#from-the-list-to-the-page)
- [Settings and recovery](#settings-and-recovery)
- [Delivery and acceptance](#delivery-and-acceptance)

## Goal

Find the conversation waiting for a sign-in on another computer, take over its page and hand it back without losing the bot's place. A user must be able to tell which computer keeps the sign-in, which conversations pause and which tab resumes.

## Decided

- 2026-12-29: Inspect a conversation without watching it. Why: browsing a list must not wake Chrome, keep a session alive or take control.
- 2026-12-29: Keep credentials and full addresses out of tab metadata. Why: links may contain private tokens and the hostname identifies the site.
- 2026-12-30: Show offline computers without cached site names. Why: A disconnected computer cannot verify continued access.
- 2026-12-30: Allow ten or thirty minutes of inactivity per computer and keep reminders per bot. Why: Limit resource use without silencing other bots.
- 2026-12-30: Require explicit address confirmation and exclude queries and fragments. Give one viewer control until handback or expiry. Why: Protect signed links and avoid interruptions during sign-in.

## Parts

| Part | State | Pull request |
|---|---|---|
| Read-only host inspection of a conversation’s tabs and activity | built | #1823 |
| Read-only list grouped by computer, with a route to the existing viewer where available | built | #1829 |
| Host control ownership, reconnect checks and client controls | built | #1838 |
| Private preview address handoff to a chosen conversation | built | #1840 |
| Computer idle interval and bot sign-in reminders | built | #1855 |
| Browser tab icons and shared headers | built | #1851 |
| Lifecycle actions and recovery | built | `9fc2df508b` |

## Open decisions

None.

## Not doing

- No shared Chrome profile across bots or computers. Moving sessions, cookies or passwords would change which account an agent can use.
- No direct client connection to the upstream daemon. The owning host enforces access.
- No merging of private previews into a bot's tab set. They have different owners.
- No change to fallback selection or automatic granting of browser access.

## Boundary today

This extends [A bot's own browser](../features/bot-browser.md), which covers installation, tools and live viewing. The baseline below is dev commit `33b9f4c5f8`. The proposed page doesn't require an upstream feature just because the CLI offers it.

| Capability | In Codync at the baseline | Proposed here |
|---|---|---|
| Installation | Host downloads agent-browser 0.45.1 and Chrome for Testing 159.0.8154.112 once per computer on first enable. Browser defaults off per bot. | Show setup state, progress and retry by computer. |
| Page work | Host tools cover navigation, history, snapshot, read, input, scroll, wait, screenshot, tabs, dialog, evaluate, uploads, downloads, ask_user and close. Plan threads have fewer permissions. | Reuse those limits. A viewer never grants an agent extra tools. |
| Live control | Dev hosts advertise open conversations. Desktop has a viewer. Terminal shows status and can return control or close. | Add one index across authorized hosts. A missing open list means unavailable, not empty. |
| Private browsing | Desktop BrowserTab renders a sandboxed iframe. Some sites block embedding. | Keep the preview separate. Only send an address on request. |
| Upstream only | The pinned CLI has its own stream. Codync disables it, including after daemon restart. | Keep it disabled. Use host frames and input. |

Sources: `host/crates/browser/src/{pins.json,install.rs,command.rs}`, `host/src/browser/{mod.rs,setup.rs,tools.rs,user.rs}`, `apps/desktop/src/renderer/views/{NavRail.tsx,chat/BrowserTab.tsx}`.

## Inspecting one session

An authorized client with control scope calls `browserSession {botId}` with the conversation ID from the selected computer. A missing or busy session returns `open: false`. Discard stale results when switching computers or conversations. An older host that does not know this method can still offer the existing viewer.

For an open session the reply carries `ownerId` (the profile owner), `botId` (the conversation), `instance` (fresh for each tab set), `control`, `asks`, `inactiveSeconds` and `tabs`. Each tab has an opaque `id` and a `site` (hostname or null). The first is current. Activity includes browser calls and viewing. A call in progress counts as active. Inspecting the session leaves the idle clock alone.

## Management inside the app

Click Browser in the far-left global rail to open a dedicated management page. Show the computers and their sessions even when no viewer is open. Selecting a session opens its details in the manager. Keep the right panel for the live page. Returning to the list or looking at details alone does not take control.

Show the owning bot, chat or thread, open tabs, current page, controller, last activity, scoped settings and an entry to watch or take over. A tab selection in the inspector previews its metadata without changing the agent's active tab. Let the host authorize and provide these additional fields on demand. The current open list alone cannot supply them. On a narrow screen use the same path as a stack, with a way back to the list. Keep the docs outside this flow.

## From the list to the page

1. Clients consume each authorized host's `hello.browser` and browser events. Group by stable computer ID, then owning bot. Show site, conversation and status. Never key by a display name or URL. Keep full addresses out of the list.
2. A session row identifies the computer, owning bot and conversation (chat or thread). The host resolves the conversation's wire `botId`. Threads share the bot profile but see their own tab sets. Tab IDs are local to a live conversation. Scope them to the browser instance and discard them on restart.
3. Selecting Watch in the details subscribes to `browserFrame` for that conversation only. Stop watching the old row and discard late frames. Selection never calls `browserOpen`, which would take control. The chat strip and Browser page lead to the same viewer.
4. Take over via `browserControl`. Wait for host confirmation before sending `browserInput`. Show the owner and warn that **all browser calls for this bot** pause. Other bots continue. Show page dialogs before accepting other input.
5. Hand back in the owning conversation. The agent resumes on its original tab even if the user inspected another. Only that conversation's pending browser request is answered. Switching rows alone neither transfers control nor answers a request.

For example, take over Release on Mac mini to sign in, switch to Metrics on MacBook and return. Release remains paused until handback or timeout. Signing in changes the shared Release profile. A sibling thread can use that sign-in later even though it cannot see this tab.

## Settings and recovery

| Scope | Proposed behavior and defaults |
|---|---|
| Computer | Show missing, downloading, ready, failed or unsupported. Retry failed setup. Idle timeout 10 minutes by default, optional 30, shared by all bots on this host. |
| Bot | Browser off by default. Login reminders on when enabled. Muting a reminder leaves the actual request visible. Disabling closes all its tabs and keeps the profile. Confirm separately before clearing the bot's site data. |
| Conversation | Watch first. Take over explicitly. Show another conversation's control as elsewhere. Close one tab separately from stopping the entire bot browser. Name affected conversations before stopping. |
| Private preview | Never share automatically. Show the sanitized destination, computer, bot and conversation. Only allow a validated HTTP(S) address, reject embedded credentials and warn about signed links and localhost on a different host. Open a new tab under the destination's network restrictions. |

Disconnect freezes input and marks the last site stale. Drop the picture, pending input and subscriptions. On reconnect fetch fresh host state, recheck access, instance and control, then watch only. Never replay clicks, login submissions or destructive actions. If access is revoked, remove cached rows immediately. Use a host-issued ownership token or equivalent per client and instance to reject stale input. The current five-minute absence timeout is checked every thirty seconds. Show expiry and require a new takeover after it. Viewing counts as activity. Stopping Chrome closes all its tabs. Deleting a bot removes its profile.

Keep passwords and codes out of chat, logs and analytics. Use a simulated sign-in in tests. Avoid retaining frames. Count outcomes and failure categories only. Rate-limit frame requests and subscribe only while visible to avoid keeping every remote browser awake.

## Delivery and acceptance

Each part above should ship with the corresponding client states, localized accessible labels, manual, analytics and tests. Desktop uses the left rail and right viewer. iOS and Android use a list and detail screen together. Terminal offers the list, status and supported actions without a bitmap viewer. Show unsupported actions explicitly. Update site illustrations where applicable.

- **List:** open Browser from the rail, drill down to a thread, inspect its tabs and open the right viewer without taking control. Two identically named bots on different hosts and two threads on one bot resolve correctly. A late frame after a switch never replaces the current picture. Missing capability, empty and offline look different.
- **Control:** race two clients, allow one writer, reject stale input after expiry, restart, revocation or reconnect. Verify the sibling waits, another bot continues and only the correct request resolves. Test a dialog and a changed tab.
- **Sharing:** cancel sends nothing. Confirm sends only the displayed URL to the selected conversation. Verify cookies, private notes and stripped tokens stay behind. Test blocked embeds, restricted destinations and an offline recipient.
- **Settings:** verify first-use download, failure and retry, per-host idle timing, per-bot reminders and explicit destructive confirmation. Closing retains login, clearing removes it. Reopen in a fresh instance.
- **Release:** exercise real desktop and phone clients against isolated hosts, terminal controls and older hosts. Verify keyboard navigation, screen reader announcements, narrow widths, both themes and legible URL fields. A prototype walkthrough is not evidence of host isolation.
