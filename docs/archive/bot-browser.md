---
description: Read when you ask why a bot's own browser is built as it is, on agent-browser and Chrome for Testing, no debugging port, one browser a bot, a view that is asked for, and the parts it was built in.
status: built
updated: 2026-12-31
---

# A bot's own browser

**Now:** [a bot's own browser](../features/bot-browser.md), with what was measured first, the whole design, its security and its limits.

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)

## Goal

A bot has a private browser of its own that keeps its sign-ins (issue #314), and the user can watch it from the conversation, take it over for a sign-in or a captcha, and hand it back (issue #392). Reached when that works in every app, with every agent Codync runs, and no other program of the computer can drive the browser.

## Decided

- 2026-12-27: The browser is driven by Vercel Labs' agent-browser, and we run its binary, not its source. Why: it has no library, and a copy would fall behind on browser fixes. Looked at again on 2026-12-30 beside other engines, and kept: [why Chrome](../features/bot-browser/engine.md).
- 2026-12-27: It runs Chrome for Testing, never the user's Chrome or their profile. Why: the user's own sign-ins stay out of a bot's reach, and everyone has the same version.
- 2026-12-27: Chrome runs on a pipe, and a switchboard of ours stands between it and everyone who uses it, instead of the ports it and agent-browser come with. Why: those have no password, so any program of the computer could drive a signed-in browser; closing them is what lets a bot stay signed in to anything.
- 2026-12-27: One browser a bot, with a set of tabs for each conversation. Why: the bot's threads share its sign-ins, and never pull a page from under each other.
- 2026-12-27: The host runs the browser, not the agent. Why: an agent in a sandbox then reaches it only through its tools, and every agent gets the same ones.
- 2026-12-27: A bot whose Sandbox setting limits its network gets no browser. Why: the browser would go around the limit.
- 2026-12-27: Without Chrome's own sandbox the browser doesn't start; Codync never adds `--no-sandbox`. Why: a bot opens pages nobody has checked.
- 2026-12-27: The switch is off by default, and turning it off keeps the sign-ins; *Delete browser data* in the same place removes them. Why: turned on again, it goes on where it was.
- 2026-12-27: Apps ask for the view's pictures, the host doesn't push them. Why: a slow link gets fewer pictures, never late ones, and it works over every connection an app has.
- 2026-12-27: While the user has the browser, the bot can't read a page, and the password fields are emptied before it gets the browser back. Why: a password the user types must not reach the bot.
- 2026-12-27: The view isn't offered to other computers' bots or to outside apps. Why: whoever watches sees signed-in pages.
- 2026-12-27: No new notification: a bot that needs the user in the browser asks with a choice card. Why: such a card already notifies.
- 2026-12-27: The terminal UI doesn't draw the page; it shows the site and who is in control, and hands back or closes. Why: not recorded.
- 2026-12-27: A browser closes after 10 minutes without a call or a viewer. Why: not recorded. Changed on 2026-12-30 (#1855): the user picks 10 or 30 minutes ([settings](../features/bot-browser/preferences.md)).
- 2026-12-29: The view and the strip showed only in Codync Dev until the phones had them too. Why: a bot could otherwise ask for the user where an app shows no page. Part 6 took that check out.

## Parts

| Part | State | Pull request |
|---|---|---|
| The crate `crates/browser`: downloads, Chrome on a pipe, switchboard, commands | built | #1724 |
| The host: the bot's setting, the `browser` tools, closing, analytics | built | #1732 |
| The switch in every app, the manual | built | #1752 |
| The host: the view, input, control, `ask_user` | built | #1755 |
| The view on the desktop, the terminal UI's line | built | #1791 |
| The view on iPhone and Android, the manual | built | #1818 |

## Open decisions

None.

## Not doing

- The user's own Chrome, or its profile: a bot never touches it.
- The browser's switch in a New bot form: a bot is made with its browser off, and the user turns it on afterwards.
- One bot's browser across computers: that is [a plan of its own](browser-sessions.md).
