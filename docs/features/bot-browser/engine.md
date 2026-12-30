---
description: Read before proposing another engine than Chrome for a bot's browser, replacing agent-browser, or writing browser automation of our own.
---
# Why a bot's browser runs on Chrome

Decided 2026-12-30: [a bot's own browser](../bot-browser.md) stays on Chrome for Testing, and agent-browser stays the part that reads its pages, clicks and types. The other engines were compared that day by what their own documentation and code say. None of them was run here.

## Why Chrome

A bot's browser has to do all of this on macOS, Windows and Linux:

1. **Keep sign-ins between restarts**, wherever a site stores them: cookies, local storage or IndexedDB.
2. **Show a live picture and take the mouse and keyboard**, so that the user can watch, and take over for a sign-in or a captcha.
3. **Open ordinary sites as they are.**
4. **Be driven in private.** Chrome opens no port: it runs on a pipe only the host holds. An open port without a password would let any program of the computer drive a signed-in browser ([measured](../bot-browser.md#what-was-measured-first)). agent-browser's own port on Windows is a [known limit](../bot-browser.md#security).
5. **Hold pages in a sandbox.** A bot opens pages nobody has checked. Chrome has a sandbox for them, and Codync [never turns it off](../bot-browser.md#security).

Chrome does all five, and no lighter engine does today. The price is memory: about 330 MB for one open page, measured on a Mac mini.

## Why agent-browser, and not our own

- **Our own would have to follow every Chrome change.** Turning a page into text an agent can act on, finding an element again, clicking and typing: agent-browser does that, and its authors keep up with Chrome.
- **It fits**: Rust, Apache-2.0, actively maintained ([its repository](https://github.com/vercel-labs/agent-browser) last changed on 2026-12-29), and pinned to one version by us.
- **We run the binary, not its source.** It has no library, and a copy would fall behind on browser fixes.
- **The layer every agent shares is ours already**: the crate `host/crates/browser` starts the browser, shares it between conversations, checks what may be asked of it and makes the live picture. Nothing above the crate speaks the browser's protocol, so an engine can be swapped below it later. One that speaks the Chrome DevTools Protocol (CDP) could keep most of the crate, if it knows the methods used there. Firefox speaks WebDriver BiDi, so the sharing, the checks and the picture would be written again.

## What was compared

As of 2026-12-30. Every number in this table is the vendor's own.

| Engine | For it | Against it, for a bot's browser |
| --- | --- | --- |
| **Kitesurf**, Cloudflare's ([announced](https://blog.cloudflare.com/kitesurf/) in August 2026, [open source](https://blog.cloudflare.com/kitesurf-open-source/) since November, Apache-2.0) | For one screenshot or HTML extraction, 4.7 to 7 times less memory and 3.1 to 3.8 times less CPU than Chromium, but 1.7 to 1.8 times slower | Made for Cloudflare Workers, with every session starting fresh. For video, WebGL, bot checks and signed-in sessions that need saved state, Cloudflare itself points to Chromium. On one's own computer it runs as a development server or a Linux container. [Its README](https://github.com/cloudflare/kitesurf#readme) says not to open untrusted sites there, since the runtime isn't a hardened sandbox, and that the engine has no authentication. The container holds about 350 MiB idle and 550 MiB after it ran pages |
| **Obscura** ([repository](https://github.com/h4ckf0r0day/obscura), Rust, Apache-2.0, version 0.3.0) | The nearest: a live picture (CDP screencast), mouse and keyboard, an optional token for its port, and builds for all three systems. It [keeps cookies and local storage](https://github.com/h4ckf0r0day/obscura/blob/main/docs/Persist-cookies-and-storage.md) | IndexedDB is lost at a restart, and [Firebase's sign-in](https://firebase.google.com/docs/auth/web/custom-dependencies), for one, is kept there by default. Page scripts [run inside its own process](https://github.com/h4ckf0r0day/obscura/blob/main/docs/Run-in-production-at-scale.md#the-container-does-not-run-as-root), so a hole in V8 gives a page all that process may do. Some CSS, web APIs and media playback may differ from Chromium, and standard builds have no WebGL. [agent-browser](https://agent-browser.dev/engines/obscura) calls its support experimental and lists gaps in element names, hidden elements, iframes and screenshots (as of Obscura 0.2.2) |
| **Lightpanda** ([repository](https://github.com/lightpanda-io/browser), Zig, AGPL-3.0) | About 16 times less memory and 9 times faster than headless Chrome over 100 pages. It can listen on a Unix socket only its user can open | Nothing to watch: its picture of a page is text only, and it has no screencast. It can save cookies to a file, but its help names no way to keep a site's other storage. On Windows it needs WSL2 |
| **Firefox** 150 or newer, [through agent-browser](https://agent-browser.dev/engines/firefox) | A complete browser on all three systems. With a profile folder of its own it should keep every sign-in (not tried) | No screencast: agent-browser has that for Chrome only, and shows Firefox by one screenshot after another. Control goes through a port that [takes one client at a time](https://agent-browser.dev/cdp-mode#attach-to-firefox) and that whoever starts Firefox has to secure. Being a complete browser too, it isn't expected to be lighter (not measured) |

agent-browser refuses a kept profile for [Obscura](https://agent-browser.dev/engines/obscura), [Lightpanda](https://agent-browser.dev/engines/lightpanda) and Firefox when it starts them. That doesn't decide it here: Codync starts the browser and agent-browser only attaches, so the table says what each engine keeps by itself.

## When to look again

When one of these, or a new engine, does all five things under [Why Chrome](#why-chrome) on all three systems. Obscura is the one to watch. By its documentation and agent-browser's, it still lacks:

- IndexedDB kept on disk;
- a sandbox for page scripts;
- support in agent-browser that is no longer experimental.

Try an engine before deciding: sign in to real sites, restart, take over, and compare its memory with Chrome's on the same pages.
