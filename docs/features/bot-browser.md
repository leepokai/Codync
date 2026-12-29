---
description: Read before you build or change a bot's own browser, for the design, what was measured first, the security decisions and where each app shows it.
---
# A bot's own browser

Decided 2026-12-27. A bot can have a browser of its own, on Vercel Labs' [agent-browser](https://github.com/vercel-labs/agent-browser) (Apache-2.0) and [Chrome for Testing](https://googlechromelabs.github.io/chrome-for-testing/). It answers issues #314 (a persistent private browser per bot) and #392 (watch it in the conversation, take over, hand back).

## Contents

- [What a user gets](#what-a-user-gets)
- [What was measured first](#what-was-measured-first)
- [Design](#design)
- [Security](#security)
- [The view in the apps](#the-view-in-the-apps)
- [Limits of the crate](#limits-of-the-crate)
- [The host's part, and its limits](#the-hosts-part-and-its-limits)
- [The switch in the apps, and its limits](#the-switch-in-the-apps-and-its-limits)
- [The view's methods, and its limits](#the-views-methods-and-its-limits)
- [Walking it](#walking-it)
- [Decisions](#decisions)

## What a user gets

The desktop rail and phone Browser tab group open conversations by computer. The terminal lists the connected computer with `Z`. The manager requests `browserSession` for the selected chat or thread. It reports hostnames in tab order with the current one first, idle seconds and an instance ID. Inspection does not start a frame subscription. Watch starts without requesting control. Take over is explicit. Leaving the manager does not answer a request. Host inspection outcomes use `browser_inspected`, and the manager screen is `browser_sessions` in analytics.

1. **Browser**, a switch in a bot's settings beside *Use the computer*, off by default. Turning the first one on downloads the browser, with progress; a failure says why and offers to try again. Every agent Codync runs gets the same tools. The bot's sign-ins stay between restarts, are its own, and never touch the user's Chrome. Deleting the bot deletes them.
2. **In the conversation**, while the bot's browser is open: a strip with the site it is on. It opens the live view, where the user watches, takes over (a sign-in, a captcha), hands back, or closes the browser.

## What was measured first

On the Mac mini (macOS 27.2, arm64), 2026-12-27, agent-browser 0.45.1 and Chrome for Testing 159.0.8154.112, in a throwaway folder:

| Question | Answer |
| --- | --- |
| Does one browser per bot work? | Yes: a profile folder and a session each. A command takes 15 to 60 ms once the browser runs |
| Which ports does it open by itself? | Two on `127.0.0.1`, both without a password: Chrome's debugging port, and agent-browser's stream, which also takes commands (`POST /api/command`). Any program of the computer, another user's too, could drive a signed-in browser |
| Can both be closed? | Yes. Chrome runs with `--remote-debugging-pipe` and agent-browser attaches (`cdp` in its config file) to a WebSocket of ours whose address is a secret; `stream disable` closes the stream and holds until its daemon restarts |
| Can a page or script open a local file? | Not from a page. The `open` command and the debugging protocol can (`file:///etc/hosts` opened) |
| Does a live view work? | Yes, over the same pipe: `Page.startScreencast` at 900 px wide and JPEG quality 50 gave 48 frames of 43 KB on average in about 2.5 s of scrolling |
| Memory | About 330 MB of memory footprint for one open page (Chrome 325 MB in 12 processes, agent-browser 5 MB) |
| Size | agent-browser 22 to 26 MB, Chrome 201 MB to download and 378 MB on disk on macOS |
| Linux? | Yes, on Ubuntu 24.04 (arm64), once two things are there: the system libraries Chrome links (`libasound2t64` was missing on a server), and leave to use user namespaces, which its AppArmor denies by default. A profile with `userns,` for Chrome's program gives it (tried); without it the browser says why it can't start |
| Inside codync-sandbox? | Not needed: the host runs the browser, like the computer-use driver, and a sandboxed agent reaches it only through its tools |

## Design

```
agent ── MCP ── codync-host mcp browser ── browserCall ──┐
apps ─── E2E channel ── browserFrame / browserInput ─────┤
                                                       host: src/browser (who may, which bot, who is in control)
                                                         │
                                              crates/browser (codync-browser)
                     agent-browser CLI + daemon ── ws://127.0.0.1/<secret> ── switchboard ── pipe ── Chrome (one per bot)
```

- **`host/crates/browser`** (`install.rs`, `chrome.rs`, `switchboard.rs`, `rules.rs`, `command.rs`, `downloads.rs`; `tests/real.rs` drives the real browser with `CODYNC_TEST_BROWSER`) knows no Codync rule: the pinned downloads (`pins.json`: version, address, size, SHA-256), starting Chrome on a pipe, the **switchboard** (several clients on the one pipe, each in a browser session of its own; what each may ask is checked there), running agent-browser's commands, and the view (frames and input).
- **`host/src/browser`** holds the rules: whose browser it is, the tools, who is in control, when it closes, the state apps show, analytics.
- **One Chrome per bot, one tab set per conversation.** The bot's chat and each of its threads attach as a session of their own. The switchboard shows each only the tabs it opened, or that were opened from them, so they never pull a page from under each other; they share the bot's sign-ins. Two Chromes never open one profile: the host starts it under a lock, and Chrome holds its own.
- **It closes** after 10 minutes without a call or a viewer, when the switch goes off, when the bot closes it or is deleted, and with the host. A conversation's tabs close after its own 10 minutes without a call or a look.
- **Frames are asked for, not pushed**: `browserFrame` waits for another picture than the one the app has (`crates/browser/src/view.rs`: a session of the host's own on the tab in front, which rests when nobody looks). A slow link gets fewer pictures, never late ones, and it works over every connection an app has.
- **Control** (`src/browser/user.rs`): while the user has it, the bot's calls wait up to 40 seconds, then answer that the user is in control. It goes back when they hand it back, look away for 5 minutes, or the browser closes; what they were still typing then stops before the password fields are emptied. A question that holds a page is dismissed for that, and a page that still can't be emptied is closed; each tab's history starts anew, so the bot can't go back to what was there before; if even that fails, the browser stays the user's. A bot asks for the user with `ask_user`, which puts up a choice card (`request_decision`'s); handing back answers it, which wakes the bot. When the user answers it themselves instead, the bot's next call takes the browser back. A card the user went away from stays, for when they come back. The user may also open the browser themselves (`browserOpen`), to sign in ahead.

## Security

| Risk | What holds it |
| --- | --- |
| Another program drives the browser | No debugging port. The switchboard's address holds 256 random bits, in a file only this user can read inside Codync's data folder, which the sandbox hides. agent-browser's stream is closed before a page is opened |
| A bot in a sandbox reads or writes files through the browser | The switchboard opens only `http`, `https` and `data:` addresses and `about:blank`, and refuses setting files on a page except ones the host staged and choosing where downloads go. What a tool uploads or saves goes through the same check as `send_file` |
| A bot whose network is limited goes around the limit | It gets no browser, and is told why ([which limit counts](#the-hosts-part-and-its-limits)) |
| A password the user types reaches the bot, a log or analytics | Input goes to Chrome through the host's own session. While the user is in control the bot's side can't read a page and gets no network events: it hears only which tabs and frames there are, with their addresses and titles, and that a dialog opened or closed, without its texts. Input is never logged or quoted in an error. Password fields, those in open shadow roots and those a page shows in plain letters (known by `autocomplete`, or by a name or id with `password`, `passwd` or `pwd`) too, are emptied before the bot gets the browser back, or the page is closed. The pages before it leave each tab's history then, as Chrome keeps them the way the user left them: the bot can't go back to one |
| A page tells the bot what to do | Page text reaches the agent inside agent-browser's boundary marks, and the server's instructions say it is data |
| Someone else watches | The view is a method of the host's API: this computer's own apps, and paired devices with the `control` scope over the end-to-end encrypted channel. A sandboxed agent's token is refused. Not offered to other computers' bots or outside apps |
| An old Chrome | The version is pinned with Codync's release and watched by `tools/check-pins.py`; a new one is fetched when the host is updated |
| Chrome's own sandbox can't run (some Linux setups, root) | The browser doesn't start and says so. Codync never adds `--no-sandbox` |

Permissions are the agent's: each call is a tool call its own mode allows or asks about.

Known limits: a bot that may run scripts on a page can leave one there that watches what is typed, before the user takes over; the user signs in on a page they opened themselves to rule that out. A password typed into a field the page doesn't mark as one, and not sent, stays there for the bot to read. A list a page opens (`<select>`) isn't in the picture; the arrow keys choose in it. On Windows agent-browser's daemon listens on a port of `127.0.0.1` without a password, so another program of the computer could send it commands. The switchboard's rules hold for those too.

## The view in the apps

| Where | What |
| --- | --- |
| Desktop | `views/browser/`: `BrowserCapsule` over the message box, `BrowserView` in a sheet, with the mouse and keyboard over the picture |
| iPhone | `CodyncUI/Browser/`: `BrowserCapsuleSlot` around the composer, `BrowserView`. `BrowserCanvas` lays the page's picture under the remote screen's touches and keyboard (`ScreenCanvas`, direct touch), and `BrowserInput` turns those into the page's |
| Android | `BrowserCapsule.kt`, `BrowserView.kt`, `BrowserSession.kt`, `core/BrowserInput.kt`: the same, on `ScreenControl` |
| Terminal UI | `view/browser.rs`: the line over the message box; the bot's Computer page hands back (`h`) and closes (`c`) |

Closing the chat viewer gives the browser back. A phone that goes to the background keeps it for 5 minutes, since signing in often needs another app for a code. The terminal UI has no picture, so an `ask_user` card can only be answered there.

## Limits of the crate

`host/crates/browser` was walked with the real browser on macOS (arm64); on Linux and Windows only CI runs it (`host.yml`, *A bot's browser, for real*, with the host's `tests/browser_e2e.rs`).

- **Platforms** (`pins.json`): macOS and Linux on arm64 and x64, Windows on x64; Windows on ARM gets the x64 build. Any other computer gets `Failure::Unsupported`.
- **Windows' sandbox**: Chrome keeps its network process in a sandbox that reads only folders open to restricted app packages (`S-1-15-2-2`), which Chrome's own installer sees to and an unpacked archive isn't. Without that right the process ends at every start, and pages being opened then fail with `net::ERR_ABORTED`. So `install` grants it, read and run only, on the browser's own folder before anything is put there. Chrome also needs `AppData\Local` in the user's folder for that sandbox, which a test's home gets from `tools/temp-home.mjs`. Limits: when the grant fails, `install` only logs a warning and goes on, so there the first pages can still be dropped; and a browser folder that is already in place is used as it is, so one copied there without `install` isn't granted anything.
- **Sign-ins that end with the browser** are saved when `Chrome::close` closes it and put back at the next start. If Chrome crashes or is killed, those are lost; the profile's other cookies stay.
- **What the rules let through**: a method of a domain outside `DOMAINS` (`rules.rs`) is refused, except the three in `BROWSER`, but every method of a listed domain passes unless `REFUSED` names it. A new Chrome's new methods in those domains are open until someone refuses them.
- **A long data folder** (`CODYNC_HOME` over about 75 characters on macOS) opens no page: a Unix socket's path has at most 103 there, and the bot is told so.
- **agent-browser's stream** is open while a command runs that had to start its daemon again: `Session::run` closes it after that command.
- **Tabs** a page opens while no client of its conversation is connected belong to nobody, so `retire` leaves them open until the browser closes, unless a client came back and was told of them. The ids of closed tabs are kept as long as the browser runs.

## The host's part, and its limits

`host/src/browser`: `mod.rs` (whose browser, opening and closing), `setup.rs` (the download), `tools.rs` (the tools and the agent-browser command of each), `call.rs` (one call and its answer), `files.rs` (uploads and saved downloads), `user.rs` ([the user in it](#the-views-methods-and-its-limits)).

- **The setting** is `browser` on a bot (`updateBot`); its threads follow it. `hello.browser` and the `browser` event hold `{supported, setup, open}` (`open`: [below](#the-views-methods-and-its-limits)), `setup.state` being `missing`, `downloading` (with `percent`), `ready` or `failed` (with `reason`, and `text`: the sentence apps translate and show). `browserInstall` tries a failed download again, `browserDeleteData {botId}` deletes what a bot's browser kept. The tools run through `browserCall`, loopback only.
- **A plan thread** may open and read pages, and ask for the user; clicking, typing, `evaluate`, uploads and saving a download are refused.
- **`close` is for the whole bot**: called in one conversation, it closes the tabs of the bot's other conversations too.
- **Only the bot's Sandbox setting counts as a network limit** (`sandbox::setting::limited_servers`). One set in the agent's own sandbox isn't seen, so such a bot keeps its browser.
- **Files** are at most 500 MB each. Copies made for an upload and finished downloads stay in the bot's browser folder after it closes, until it opens again, its browser data is deleted or the bot is.
- **Calls of one conversation run one after another**, and each has 5 minutes in all, its wait for the ones before included: of several long `wait`s sent at once, the last can end without an answer.

## The switch in the apps, and its limits

**Browser** is on the bot's Computer page and, beside *Use the computer*, in the settings sheet that *Edit profile* opens, in the iPhone, Android and desktop apps; in the terminal UI on the Computer page (`b`, `t` tries again, `d` deletes the data) and in the bot's settings. A host without `hello.browser` shows none.

- **No client's New bot form has it**: a bot is created with its browser off, and the user turns it on afterwards.
- **Deleting the data is offered only while the switch is on.** The apps show it once the browser is ready; the terminal UI's `d` also works while the download runs or has failed.
- **In the settings sheet** the phones show how the download goes but not *Delete browser data*, which is on the Computer page. The desktop shows both there, by the saved setting: they change only after Save.
- **A test's host never downloads the browser**: it says the download failed, unless it runs with `CODYNC_BROWSER_DOWNLOAD=on` (`test_host::downloads_the_browser`).

## The view's methods, and its limits

Each takes a `botId`, a bot's or a thread's: `browserFrame {after}` (the next picture, who has control, the page's address and the question it asks), `browserInput {inputs}`, `browserControl {take}`, `browserOpen` (opens it and takes over) and `browserStop`. `hello.browser.open` lists each conversation with a tab: `{botId, site, control, asks}`, `control` being `bot`, `user` or `elsewhere` (the user has it in another conversation of the bot).

- **One writer**. Send frame `instance` on takeover or `leased: true` on open. Keep the returned `lease` in memory for frames, input and handback. Only owner frames show `user` and renew control. Older clients are device-bound and cannot use a leased browser.
- **Control is the whole browser's**: while the user has it in one conversation, the bot's calls wait in all of them. Handing back answers only the card of the conversation they took over in; one in another stays for the user to answer.
- **The bot goes on in its own tab**: when the user ends in another one, the bot's current tab stays the one it was on. Its `tabs` tool lists both.
- **While a page asks something** (an alert, a confirm), any input but the answer to it is dropped without an error, so an app has to show the question. A question the page asked before anyone looked is shown too, without a picture, and answered on the session that heard it, the host's own where there is one: the host is on every new tab before its page runs, so a question asked as the tab opens is heard too.
- **Only the user can answer a question a new tab asks as it opens.** The bot's own tools can't: `tabs` opening such a page fails with a time-out after about 40 seconds, a click that opens one returns after about 15, and `dialog` then finds no question to answer.
- **A page that crashed** loses its picture until the user loads it again. On Linux Chrome doesn't always tell of a crash (`Page.crash` leaves the process hanging there), and then the last picture stays.
- **Times are looked at every 30 seconds**: control goes back up to that much later than 5 minutes after the last look, and `asks` can stay true that long after the card was answered.

## Walking it

A test's host never downloads the browser, so the walks through the real one run only on a sandbox that was given it, and are left out everywhere else, CI included: `browser/app` in the sandbox's data folder, filled by the crate's own test (`CODYNC_TEST_BROWSER=<empty folder> cargo nextest run -p codync-browser` in `host/`, then a link to that folder). They are `e2e/bot-browser-view.spec.ts` on desktop and `apps/maestro/bot-browser.yaml` on both phones: a page to sign in on, a bot that asks for the user there, taking over, typing, the page's own question, handing back, closing. Android's was walked in the cloud on 2026-12-29, on a throwaway branch: before the flow, `android-e2e.yml` allowed user namespaces (`sysctl kernel.apparmor_restrict_unprivileged_userns=0`), started the host with `CODYNC_BROWSER_DOWNLOAD=on` and called `browserInstall`. It isn't there for good, since `browser-switch.yaml` needs a host whose download fails. The UI screenshots draw the view from the demo's story (`browser`).

## Decisions

- **The binary, not its source.** agent-browser has no library, and a copy would fall behind on browser fixes.
- **Chrome for Testing, not the user's Chrome.** Never their profile, and the same version for everyone.
- **A switchboard instead of the ports it comes with.** They have no password; closing them is what lets the bot stay signed in to anything.
- **Off keeps the sign-ins**, so turning it on again goes on where it was. *Delete browser data* in the same place removes them.
- **No new notification.** A bot that needs the user in the browser asks with a choice card, which notifies as any does.
- **The terminal UI doesn't draw the page**, which its Computer page says: it shows the site and who is in control, and hands back or closes. Its line over the message box is about the bot's own chat, since threads have no chat page there.
