# Computer use and remote screen, split

Proposed 2026-12-12; the maintainer asked for all of it on 2026-12-19. Phase 0 (the spike) ran that day: [what it found](#phase-0-what-the-spike-found) changed the portal part below. No product code is written yet. [What was decided](#decisions) is at the end. Today one helper, Codync Screen, does two different jobs on Linux and macOS, and the host ties them together with one switch. This plan pulls them apart:

- **A. Computer use**: bots control the computer. Light: one screenshot at a time, click and type, the focused field, a window or accessibility tree.
- **B. Remote screen**: people view and control the computer from a phone or the desktop app. Heavy: live capture, H.264 encoding, WebRTC (GStreamer and PipeWire on Linux, ScreenCaptureKit and VideoToolbox on macOS).

Sources of truth this plan relies on: [computer use](../features/computer-use.md), [remote screen](../features/remote-screen.md), [Linux servers](../guides/linux-servers.md), the user manual's [computer use page](../../web/content/docs/computer-use.mdx), [Windows remote screen](windows-remote-screen.md) (planned), and the code under `host/src/screen/`, `apps/screen-linux/`, `apps/screen-macos/`, `packaging/cua-driver/`.

Already in `dev`, so no phase does it again:

- X11 and Sway computer use without Codync Screen, `type_login` reading the field in the host over AT-SPI, every client's `controlReady` being the host's `computerUse` (#960).
- Both ends of screen.sock checking the other, and no driver socket on macOS (2.62.0, #962): Codync Screen relays `driverTools`/`driverCall`.
- One driver session per bot (#1007).

## Where things are today

| | macOS | Windows | Linux X11, Sway | Linux GNOME, KDE (Wayland) |
| --- | --- | --- | --- | --- |
| Bot tools come from | cua-driver, run by Codync Screen on pipes only it holds (`Driver.swift`, relayed as `driverTools`/`driverCall`) so macOS counts it under Codync Screen's grants | cua-driver, started by the host | cua-driver, started by the host | Codync Screen's portal session: `helper_tools.rs` pixel tools (`screenshot`, `click`, `type`…) over screen.sock |
| type_login reads the field with | Codync Screen (`focusedField`, AX) | the host (UI Automation, `focus_windows.rs`) | the host over AT-SPI (`focus_linux.rs`, `focus_tree.rs`) | the host over AT-SPI |
| Computer use needs Remote screen on | yes | no | no | yes |
| Remote screen | Codync Screen (Swift) | none yet | X11: `codync-screen` (Rust + GStreamer). Sway: none with xdg-desktop-portal-wlr alone, which has no RemoteDesktop portal (`portal.rs` asks for it; read from the code, not run) | `codync-screen` |

What ties A to B now:

- `Backend::Helper` (`host/src/screen/computer.rs`): on GNOME and KDE every bot action is a screen.sock request to `codync-screen` (`screenshot`, `input`, `uiTree`, `openApp` in `apps/screen-linux/src/main.rs`), which holds the only portal session. No helper, no computer use.
- `codync-screen` is built on Ubuntu 24.04 against the system GStreamer 1.22+ (`host.yml`), so it needs glibc 2.39. The host is static musl and runs anywhere; on 22.04 or Debian 12 the helper fails to start, and on GNOME that takes computer use down with it.
- One switch on macOS, GNOME and KDE: where `through_screen()` is true, `computer_use()` needs the Remote screen switch (`screen_enabled`).
- The screen.sock protocol is written down only in the doc comment at the top of `host/src/screen/mod.rs`, which is already behind the code (no `session` state `failed` with its `error`). On the Rust side it's `serde_json::Value` apart from `Display` and `HelperStatus` (`protocol.rs`); Linux matches strings in `main.rs`; Swift reads `[String: Any]` (`HostLink.swift`). Nothing checks that the three agree, and there is no protocol number (only the `trickle` flag in `status`; Linux also sends a `version` there that `HelperStatus` doesn't have and silently drops).
- The OS code for A lives in several places: the cua-driver client and its spawning in `host/src/screen/cua.rs`, UI Automation in `focus_windows.rs`, AT-SPI in `focus_linux.rs` + `focus_tree.rs` and again in `apps/screen-linux/src/a11y.rs`, the portals in `apps/screen-linux/src/{portal,portal_input}.rs`.

## Target architecture

```
host/
├── crates/computer/            codync-computer: OS only, no Codync logic
└── src/screen/                 Codync policy: tools, plan threads, type_login, lock, capability, viewer sessions
apps/
├── screen-protocol/            screen.sock schema + fixtures, shared by host, Linux and Swift tests
├── screen-linux/               codync-screen: viewers everywhere; on GNOME/KDE also the portal session, bot stills and input
└── screen-macos/               Codync Screen: unchanged behavior, still the TCC owner
```

### A: `host/crates/computer` (`codync-computer`)

A crate shaped like `codync-agent`: OS facts and drivers, nothing about bots, threads, logins or switches. Pure Rust plus D-Bus (zbus, ashpd, atspi), so the host stays a static musl binary that runs on any distro, 22.04 included; nothing in it links GStreamer, PipeWire or a glibc-only library.

```
host/crates/computer/src/
├── lib.rs           the shared types (PointerEvent, KeyEvent, FocusedField, UiNode)
├── session.rs       what this session is: macOS, Windows, X11, Sway, GNOME/KDE Wayland, none (moved from cua.rs linux_session/x_display, helper.rs graphical_session)
├── capability.rs    Support (Full, Partial, Unsupported) with a Reason enum, named as in codync-sandbox's `Support`
├── cua/             cua-driver on every system: tools.rs (cua_tools.json, which tools only look), result.rs (what the agent reads), client.rs (the two transports), spawn.rs (Windows, Linux: beside the host, socket or pipe, env, liveness stdin)
├── input.rs         key names to keysyms, modifiers, drag paths; frame pixels to what a click takes
├── portal/          GNOME/KDE Wayland: session.rs (RemoteDesktop + ScreenCast, restore token), input.rs; no frames
├── atspi/           Linux accessibility: focused field (focus_linux.rs + the pure walk in focus_tree.rs), tree (apps/screen-linux/src/a11y.rs)
└── uia/             Windows UI Automation: focused field + fill (from focus_windows.rs)
```

The backends:

| Backend | Where | Screenshot | Input | Focused field / tree |
| --- | --- | --- | --- | --- |
| `cua` | Windows, Linux X11, Sway; macOS through Codync Screen | the driver | the driver | Windows: `uia`; Linux: `atspi`; macOS: Codync Screen (`focusedField`) |
| `portal` | GNOME, KDE and other Wayland desktops with the RemoteDesktop and ScreenCast portals | one frame of the session's stream, from `codync-screen`, which holds the session ([decision 2](#decisions)) | RemoteDesktop portal: absolute pointer on the session's ScreenCast stream, keysyms | `atspi` |

**macOS uses the same client code**, and nothing about it changes for the user. Only the host's side of the code moves; whatever macOS ties a permission to stays where it is.

| Moves into `codync-computer` | Stays in the host | Stays in Codync Screen (Swift), unchanged |
| --- | --- | --- |
| The tool list and its fallback (`cua_tools.json`, `offered`, `read_only`, `tools`, `listed_tool`) | The screen.sock connection and both peer checks (`helper.rs`, `peer.rs`) | Starting cua-driver and holding its pipes (`Driver.swift`) |
| Result shaping (`agent_content`), the call timeout, putting a session id into a call | Which session a bot gets (`session(bot)`), **Use the computer**, plan threads, the lock, the Remote screen rule | The Screen Recording and Accessibility grants |
| The relayed transport: `driverTools`/`driverCall` sent through a one-method trait the host's link implements | The implementation of that trait; `requestPermission` | Reading the focused field (AX), capture, WebRTC, input |
| The `FocusedField` type and reading one from `focusedField`'s reply | `type_login`'s checks (`login.rs`) | Checking that its host is ours (`PeerIdentity.swift`) |

The trait exists because the crate can't depend on the host; it carries a method and its parameters and knows no policy.

**Who calls what.** There is no common backend type: each side uses the modules it needs.

- The host uses `session`, `capability`, `cua` (macOS, Windows, X11, Sway), `atspi` and `uia`. On GNOME and KDE it sends a bot's still and input to `codync-screen` over screen.sock, as today, and reads the tree and the focused field itself.
- `codync-screen` uses `input` and `portal`, the latter behind a crate feature so the host doesn't build it. It is the only holder of a portal session.

The cua driver stays a pass-through (`cua::Client::call(session, name, args)`), because Codync's tool list for it is the driver's own tools (window state, element tokens, `set_value`, `invoke_menu`); flattening them into a few operations would lose what makes background actions work. The host's policy layer picks the tool set per backend, as `computer_tools` does today.

**Screenshot and click coordinates match.** A still for a bot is **one frame of the same ScreenCast stream its clicks go to**, scaled to 1280 px on the long edge as today. `NotifyPointerMotionAbsolute` takes pixels of that frame on GNOME, so one scale factor maps a click back, at any monitor scale. The plan's first idea, cropping the Screenshot portal's whole-desktop image by each stream's `position` and `size`, doesn't hold: with fractional scaling on, GNOME 46 gives the stream's `size` in logical pixels, takes clicks in frame pixels, and draws the whole-desktop image at a third scale ([measured](#coordinates)); KDE 5.27 gives no `position` at all. The screenshot result names its monitor, and `click` takes it, so the bot never clicks on a monitor other than the one it saw.

**One portal session, one dialog, held by `codync-screen`** as today, so nobody approves again. The host runs it while Remote screen is on **or** a bot may use the computer, and turning Remote screen off only ends and refuses viewers: it doesn't stop the helper, which would end the session. `codync-screen` links `codync-computer` for the session and input code, so the code exists once. A bot on GNOME or KDE needs `codync-screen` and GStreamer's PipeWire plugin, which phase 5's 22.04 build makes available from Ubuntu 22.04 and Debian 12 on.

Not chosen: the host holding the session and passing its PipeWire fd to `codync-screen`, which this plan first recommended. The fd does stream in another process, but the host can't read a frame itself (a PipeWire client isn't pure Rust, and the host is a static musl binary), so its stills would come from the Screenshot portal: a second approval on GNOME 46, a dialog for every shot on GNOME 42, and a scale it would have to learn elsewhere.

### Policy: `host/src/screen/`

Stays in the host: the `computer` MCP tool list per backend, plan threads look-only, takeover look-only, `type_login`'s site and password-field checks (`login.rs`), the computer lock (`lock.rs`), when computer use is allowed, the capability report, viewer sessions, signaling and quality. `cua.rs` (all but a bot's session name), and `focus_windows.rs`, `focus_linux.rs` and `focus_tree.rs`, leave for the crate. `helper_tools.rs` stays as the portal backend's tool list (names, schemas, the 1280 px scale) and loses what `codync-computer` does.

**Computer use no longer depends on Remote screen** on Windows, Linux X11 and Sway (built, #960), and with this plan on GNOME and KDE too, where the helper also runs for bots while viewing is off. That loosens a switch people already set, so [nobody gets it silently](#when-remote-screen-was-off). Computer use is then allowed by the bot's **Use the computer** switch plus the computer-use capability being ready; Remote screen's switch only decides whether people can view. No new computer-wide switch: the per-bot switch is that decision, and a computer whose owner wants no bot on it simply has none switched on. macOS keeps today's rule (computer use needs Codync Screen running and Remote screen on).

### B: remote screen helpers

- `apps/screen-linux` (`codync-screen`) keeps capture, encoding, WebRTC, signaling, stats, the X11 shared `ximagesrc`, viewer input parsing and letting go of a leaving viewer's held buttons (`Held`, `release_held` in `main.rs`). `uiTree`, `openApp` and `a11y.rs` leave for `codync-computer::atspi` in the host.
  - Its modules split the same way: `control/` (the portal session, a bot's still, input; calls into `codync-computer::{portal,input}`) and `viewer/` (capture pipelines, encoding, WebRTC, signaling, stats). `control/` doesn't use `viewer/`; both take frames from one small `source` module. `screenshot` and `input` stay requests, typed by the protocol.
- It becomes optional everywhere but on GNOME and KDE: the host runs fine without it, and the capability says "remote screen: unsupported, helper missing / GStreamer missing (plugin) / too old a system". `install.sh`, Homebrew and `codync-host update` install it when it can run, and skip it with a reason when it can't.
- `apps/screen-macos` keeps its behavior: Screen Recording and Accessibility owner, cua-driver starter, AX focused field, capture and WebRTC. Only its protocol decoding gets a fixture test.

### Why Codync Screen holds the macOS grants

Decided 2026-12-13. On macOS, Codync Screen stays the only holder of Screen Recording and Accessibility; the host never gets them, and the split doesn't move them.

- **Agents' shell commands must not inherit them.** macOS attributes a child process to its responsible app. If the host held the grants, every command an agent runs under it would hold them too: an npm install script calling `screencapture`, or anything posting events, would reach the screen and the keyboard past the host's **Use the computer** switch, plan threads' look-only rule and `type_login`'s checks. With the grants in Codync Screen, the only way to the screen is the host's `computer` tools, which apply those rules.
- **Native APIs.** Capture and encoding use ScreenCaptureKit and VideoToolbox from Swift.
- **The host decides, Codync Screen executes.** Which bot may use the computer, and with which tools, is always the host's policy (`host/src/screen/`); Codync Screen starts the driver and answers requests, and holds no policy of its own.
- **Windows and X11 have no such gate.** Any process of the user can capture the screen and send input there, so the host's rules cover bots using the `computer` tools, not an agent's own shell. Only [codync-sandbox](../features/codync-sandbox.md) can limit that direct access.

**Who can reach the grants (Built in 2.62.0).** Both sockets that once let any process of the user act with Codync Screen's grants are closed: Codync Screen runs cua-driver on pipes only it holds and relays the host's `driverTools`/`driverCall`, and both ends of screen.sock check the peer before the first message (macOS: the code signature from the audit token, Codync's team as `codync-host` or Codync Screen; Linux: `SO_PEERCRED`, the host's own child and the helper's own parent). How it works and what's left (a process that can write `~/.codync` itself, which codync-sandbox hides): [who can reach the driver](../features/computer-use.md#who-can-reach-the-driver), [who is on screen.sock](../features/remote-screen.md#who-is-on-screensock). Phase 1 keeps these checks when the protocol moves to `apps/screen-protocol/`; the table above shows the macOS relay.

### Nobody approves again

An acceptance condition of every phase: **an update never makes an existing user approve again** where the desktop can remember the approval, and where it can't, the user is told.

#### macOS

macOS remembers Screen Recording and Accessibility for Codync Screen by its bundle id and the signing requirement it was approved with. Today's, read with `codesign -d -r-` from the released app (2.60.0):

```
identifier "com.pokai.Codync.screen" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6]
and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "7FUM8A8H72"
```

What would break it, so no phase does it:

- Another bundle id (`CODYNC_SCREEN_BUNDLE_ID` in `apps/project.yml`), team, or kind of signature (ad hoc, Apple Development, or a re-sign that writes its own requirement).
- Anything else capturing or sending input: the host, or a cua-driver started by the host. macOS would count it under that program, and ask.
- Starting Codync Screen as a child of another app instead of by launchd (`Contents/Library/LaunchAgents/com.pokai.Codync.screen.plist`, `BundleProgram`), which can move the responsibility to that app; starting cua-driver other than directly from Codync Screen.
- Renaming or moving `CodyncScreen.app` inside the app: not part of the requirement, but the launchd registration (`screen.ts`, `helperStamp`) points at it, and the user may be asked for background permission again.

How it is checked:

1. **In CI, every release build** (phase 1): `release-desktop.yml` already verifies the identifier and the team. It also compares the whole designated requirement, the bundle's path, the launchd label and `BundleProgram`, and cua-driver's signer with values kept in the repository, so a change to any of them is a deliberate edit.
2. **By upgrading, before each release that has a phase of this plan**: on a Mac where the released app has both grants, note `capture` and `input` in `screenStatus`, update to the new build (same signing), and compare: both still true with no dialog and no visit to System Settings, and a bot reads a background window. Never after `tccutil reset`, which hides exactly this fault. Codync Dev is signed with an Apple Development certificate, so an upgrade of Dev shows the flow but not production's requirement: the last check is the signed release build.

#### GNOME and KDE

- **The old token keeps working**, because the program asking doesn't change. The portal files a token under the caller's app id, which for a program outside a sandbox comes from its systemd unit: an id only when the unit's name starts with `app-`, else empty (xdg-desktop-portal 1.14.4, 1.18.4 and 1.20.0, read from the source). `codync-host.service` and the `codync-screen` it starts have the empty one; the spike restored a token between two differently named units of that kind. The D-Bus connection doesn't matter for a token that was asked to last until revoked.
- What would break it: naming the unit `app-…`, starting the host from a desktop entry's own scope, or calling `org.freedesktop.host.portal.Registry` (`ashpd::register_host_app`). A check in `screen-linux.yml`'s GNOME job restores a token made by the last release's `codync-screen`.
- An unknown token isn't an error: the portal drops it and shows its dialog (read from the source).

**What a host restart does.** The docs said the session survives a host reconnecting. That is true only while the same host runs: `codync-screen` accepts only the host that started it, and quits when that one is gone (`main.rs`, `peer.rs`), after an update and after a crash alike. Starting again, it deliberately opens nothing, so **today bots on GNOME and KDE stop working after every host restart until someone opens Computer access and presses the button**, with a valid token too.

| After a host restart | Today | If the host held the session | This plan: `codync-screen` holds it |
| --- | --- | --- | --- |
| GNOME 46 (token) | Button pressed at the computer, no dialog | Reopens by itself, no dialog | Reopens by itself, no dialog |
| GNOME 42 (no token) | Button and dialog | Button and dialog | Button and dialog, now announced |
| KDE 5.27 (no token; opened without a dialog in the spike) | Button | Button | Button, now announced |
| KDE 6.3 (from the source, not run) | As GNOME 46 | As GNOME 46 | As GNOME 46 |
| A bot's still | From the session | A second approval (GNOME 46), a dialog for every shot (GNOME 42) | From the session |

So holding the session in the host would restore it just as well where there is a token, but costs new approvals for stills, and wins nothing on GNOME 42. `codync-screen` keeps it everywhere. Keeping the helper alive across host restarts would spare GNOME 42 its dialog, but means accepting a host that isn't its parent, which is what the [peer check](../features/remote-screen.md#who-is-on-screensock) rests on; not in this plan.

Phase 4 therefore adds:

- With a saved token, the helper reopens the session by itself when it starts. If the desktop refuses or the dialog is dismissed, it deletes the token and doesn't ask again by itself: **at most one dialog** nobody pressed a button for.
- Without a session, a bot's call is refused with a reason that says what to do, and the first refused call since the session was lost puts one notice in that bot's chat (`EntryKind::Notice`, which every client shows): "ubuntu-desk needs screen approval again. On that computer, open Codync → Settings → Computer access." The Computers page says the same.

#### When Remote screen was off

Until now, Remote screen off also kept bots from acting on GNOME and KDE. On the first start of the version with phase 4, on such a computer with Remote screen turned off by hand, the host turns **Use the computer** off for the bots that had it on, and puts one notice in each one's chat: "Remote screen no longer stops bots on ubuntu-desk, so Use the computer was turned off for this bot. Turn it on to let it work while Remote screen is off." Nothing can do more than it could before until someone says so. It happens once (a key in the host's store), in the release notes of both phone apps and the release. Other computers are untouched: macOS keeps its rule, and Windows, X11 and Sway have been independent since #960.

### Building codync-screen for more distros

1. **Build on Ubuntu 22.04** (glibc 2.35, GStreamer 1.20.3) with gstreamer-rs's `v1_20` features instead of `v1_22`. **Proven** for a plain X display with software encoding ([results](#codync-screen-built-on-ubuntu-2204)): one binary runs on 22.04, 24.04, 26.04 and Debian 12. The only 1.22 call in the helper is one data-channel send. Cost: on GStreamer 1.20 `webrtcbin`'s stats name no candidate pair, so on 22.04 itself the host never learns a session's real path and keeps its first guess (LAN, or remote when TURN was handed out).
2. **Bundle GStreamer** (the plugin subset, AppImage-style beside the binary). Any glibc, but tens of megabytes per architecture, and a GStreamer and OpenSSL whose security updates we then ship ourselves. Not tried.

Decided: 1, falling back to "unsupported, too old a system" below glibc 2.34 (what the 22.04 binary needs). The [Windows plan](windows-remote-screen.md) has to bundle GStreamer anyway; if that lands first, its packaging can be measured for Linux too.

## The screen.sock protocol, defined once

`apps/screen-protocol/`:

- `schema.json`: JSON Schema of every request, reply and notification, keyed by `method`. Today's set: helper to host `status`, `session` (`connected`, `closed`, `failed` with `error`: `capture`, `encode`, `pipeline`), `candidate`, `refused {reason, count}`, `stats`; host to helper `requestPermission`, `answer`, `candidate`, `tune`, `close`, `closeAll`; macOS `focusedField`, `driverTools`, `driverCall`; Linux `screenshot`, `input`, `uiTree`, `openApp`. Phase 4 takes the last two out.
- `fixtures/<method>.<case>.json`: one file per message shape, the edge cases included (no `display`, `trickle` missing, an error reply).
- A `protocol` integer in `status`, which the host checks against the range it speaks; a helper outside it gets an "update Codync Screen" status instead of half-working.

Who tests against it:

- Host (`cargo test`): typed serde enums for every message replace `serde_json::Value` in `helper.rs`/`viewer.rs`; a test round-trips every fixture and checks it against the schema (`jsonschema` crate, dev-dependency).
- `codync-screen`: the same fixtures through its own types, in `screen-linux.yml`, whose `paths` gain `apps/screen-protocol/**` (and `host/crates/computer/**` once it links the crate).
- Swift: `apps/screen-macos-tests` reads the fixtures from the repo (`#filePath`-relative) and decodes them with the Codable types that replace `[String: Any]` in `HostLink.swift`; `screen-macos.yml` runs it, today only on pull requests into `main`: a drift would surface at release, so it also runs on a pull request into `dev` that touches `apps/screen-protocol/**` or `apps/screen-macos*/**`. Swift never links Rust.
- `tools/repo-lint.mjs`: every `method` in the schema has at least one fixture, and every fixture names a known `method`.

Fixtures alone only prove that each side reads them, not that what it sends matches them: a field a sender adds without touching the fixtures would pass. So the senders' real output is checked too: the schema forbids unknown fields (`additionalProperties: false`), the Rust types use `deny_unknown_fields` and the Swift tests decode strictly, and each side's tests serialize the messages its own code builds (the host's requests through the same functions `helper.rs` and `viewer.rs` call, the helpers' `status`, replies and notifications through theirs) and validate them against the schema. A field one side adds without the schema then fails its own test, and one added to the schema without a fixture fails the repo lint, so a protocol drift fails CI. The desktop's stand-in helper (`apps/desktop/e2e/screen-helper-stand-in.mjs`) answers from the same fixtures where it can.

## Capability model

Each computer reports what it can do, honestly, in the shape of codync-sandbox's `Support` (`Full`, `Partial`, `Unsupported`), with an enum where that has sentences:

```json
"capabilities": [
  {"feature": "computerUse", "level": "partial", "backend": "portal", "reason": "asksAfterRestart"},
  {"feature": "remoteScreen", "level": "unsupported", "reason": "helperMissing", "detail": "gstreamer1.0-nice"}
]
```

- `level`: `full`, `partial`, `unsupported`. `reason`: an enum (Rust `Reason`, never free text), so each client words it in its own language; `detail` only names a package or version.
- Computer use reasons: `needsSetup` (grants or portal not approved yet), `noDisplay`, `noPortal` (Wayland without RemoteDesktop, e.g. a wlroots desktop other than Sway), `driverMissing`, `helperNotRunning` (macOS, GNOME, KDE), `remoteScreenOff` (macOS only), `asksAfterRestart` (partial: the desktop has no restore token, so someone at the computer approves again after every restart: GNOME 42), `noAccessibility` (partial: no AT-SPI or UIA, so type_login refuses), `elevatedWindows` (partial, Windows: admin windows are out of reach).
- Judged by what the desktop did, not by the portal's `version`: KDE 5.27 says RemoteDesktop version 2 and still gave no restore token and no `position`.
- Remote screen reasons: `helperMissing`, `gstreamerMissing`, `systemTooOld`, `notOnWindows` (until the Windows helper), `noDisplay`. Remote screen being switched off is not a capability: `enabled` stays its own field.
- Where: in the host's screen state (`screenStatus`, the `screen` event) beside `enabled` and `computerUse`. `computerUse` stays the live "bots can act now"; `capabilities` says why or why not. Additive, so no `minApp` raise.
- Computed by `codync-computer` (session detection, driver present, AT-SPI bus) and the host (helper connected, its grants and whether the portal gave a restore token, both from its `status`, `protocol` match), recomputed when the helper connects or leaves and when setup finishes.

## Client changes

Every client in the same change (iOS, Android, desktop on macOS/Linux/Windows, TUI), plus the website. The look is agreed on an HTML mockup before any of it is written:

- **Computers page / Manage computers / TUI computer view**: two rows per computer, "Computer use" and "Remote screen", each Ready, Partial (reason) or Not available (reason), with the setup action where there is one. Same words everywhere.
- **Bot editor's Use the computer switch**: its note reads the computer-use capability (not the Remote screen switch); off-limits only when computer use is `unsupported`.
- **Computer access setup (desktop)**: on GNOME/KDE the **Choose screen and allow control** step opens the one portal session (`requestScreenPermission {portal}`, to `codync-screen` as today). Remote screen gets its own row: ready, missing helper with the package to install, or not supported here.
- **Viewer**: an `unsupported` remote screen shows the reason instead of trying to connect.
- **Website**: `web/content/docs/computer-use.mdx` (the "Both run through Codync Screen" intro is no longer true on Linux and Windows), `linux-servers.mdx`, and the rebuilt app views and screenshots that show the Computers page or Computer access.

## Migration, no legacy kept

- `Backend::Helper` is renamed to `Backend::Portal`. `through_screen()` stays true on GNOME and KDE: `computer_use()` there still needs the helper connected and both grants, and only its `enabled()` condition goes (macOS keeps it). `codync-screen`'s `uiTree`/`openApp` are deleted, not kept for old helpers: a host with this change and an older `codync-screen` gets the `protocol` mismatch and says to update (they ship in one archive, so this only happens with a hand-copied binary).
- The pixel tool names for the portal backend (`screenshot`, `click`, `type`…) stay as they are today; bots see no change in the tool list.
- [Nobody approves again](#nobody-approves-again): the portal session and its token stay with `codync-screen`, the macOS grants with Codync Screen.
- macOS: no change in behavior or permissions; the code that talks to Codync Screen moves inside the host, and the protocol gets types and fixtures.
- Docs: [computer use](../features/computer-use.md) and [remote screen](../features/remote-screen.md) are rewritten around the split, [file structure](../architecture/file-structure.md) gains the crate and `apps/screen-protocol/`, [upstream agent bugs](../upstream-agents/README.md) is unaffected.

## Phases

Each phase is its own PR into `dev`, through after-code-change, built in this order; the whole plan is built, none of it left as a follow-up. `host/src/screen/` and `apps/screen-*` are the full [tier](../guides/after-code-change.md#tiers) (the macOS and Linux Playwright suites here, Windows in CI), so every phase but 0 walks all three systems.

| PR | Phase | Waits for | Risk |
| --- | --- | --- | --- |
| – | 0. Spike | done, below | – |
| 1 | 1. Protocol fixtures | nothing | Low: no behavior change. A strict decoder refusing a field an installed helper sends (`version` on Linux) would cut Remote screen off |
| 2 | 5a. Build `codync-screen` on 22.04 | nothing | Low to medium: the release binary changes for every Linux user; hardware encoders weren't covered by the spike |
| 3 | 2. The crate | 1 | Medium: code moves on three systems; `type_login` is a security check and must refuse exactly what it refuses now |
| 4 | 3. Capability model + UI | 2, the mockup agreed | Medium: every client plus the website; wrong words more likely than wrong behavior |
| 5 | 4. Portal backend | 2, 5a | High: GNOME/KDE, few machines to test on |
| 6 | 5b. `codync-screen` optional, 6. crate release | 4 | Low |

**0. Spike (done 2026-12-19, no product code).** [What it found](#phase-0-what-the-spike-found).

**1. Protocol fixtures.** `apps/screen-protocol/`, typed messages in the host, Linux and Swift, the `protocol` number. No behavior change.

- Files: new `apps/screen-protocol/{schema.json,fixtures/}`; `host/src/screen/{mod,protocol,helper,viewer,signaling,quality,computer,helper_tools,login,peer}.rs`; `apps/screen-linux/src/{main,link,sessions,stream,stats,candidates,bus,backend}.rs`; `apps/screen-macos/HostLink.swift` and the files that build its messages; `apps/desktop/e2e/screen-helper-stand-in.mjs`; `tools/repo-lint.mjs`; `.github/workflows/{screen-linux,screen-macos,host}.yml` paths.
- Tests: fixture round trips and sender checks on the three sides; `host/src/screen/helper/tests.rs`, `signaling/tests.rs`; `apps/screen-macos-tests`; `remote-screen.spec.ts`, `computer-use-ready.spec.ts`; Maestro tag `remote-screen`.

**2. The crate.** `host/crates/computer` with `session`, `cua`, `atspi`, `uia`; the host's policy layer uses it. No behavior change; the tests move with the code. `codync-computer` 0.1.0.

- Files: `host/Cargo.toml` (workspace member, dependency; `atspi`, `windows` and similar dependencies move), `host/crates/computer/{Cargo.toml,README.md,LICENSE,src/}` (edition, lints and license as in `host/crates/sandbox/Cargo.toml`); out of the host: `focus_linux.rs`, `focus_tree.rs`, `focus_windows.rs`, `cua.rs` but for `session(bot)`, `cua_tools.json`, `graphical_session` in `helper.rs`; `host/src/screen/{computer,login,mod,permissions}.rs` call it; `helper.rs` implements the relay trait. `packaging/cua-driver/tools.mjs` writes `cua_tools.json` to its new place. No file under `apps/screen-macos/` changes.
- What names crates by path and has to learn this one: the `platform` rule in `tools/after-code-change/plan.mjs`, the `PATHS` of `.github/workflows/desktop-e2e.yml` (Windows on the PR), `SENSITIVE` in `tools/pr-gate.py` (with `host/src/screen/{peer,login}.rs`, which aren't listed today), [file structure](../architecture/file-structure.md), [Windows in CI](../guides/test-stack.md#windows-in-ci). The crate version rule in `AGENTS.md` and a `computer-crate.yml` come with the first publish (phase 6); until then `publish = false`.
- Tests: the [upgrade check](#macos) on macOS; a relay stand-in (tool list, call, a helper that isn't connected); the moved unit tests (line protocol, `focus_tree`'s fake tree), a table of session environments, `login.rs`'s refusals; Clippy for Windows; `type_login` walked on macOS, Linux X11 (Lima) and Windows (the UTM VM).
- Doc line references to move: `computer.rs`/`helper.rs`/`helper_tools.rs` in [remote computers and groups](remote-computers-and-groups.md), the file names in [computer use](../features/computer-use.md).

**3. Capability model.** Host computes and sends `capabilities`; all clients and the TUI show the two rows; user manual updated.

- Files: `host/src/screen/{computer,mod,protocol,permissions}.rs`, `host/crates/computer/src/capability.rs`; iOS `ScreenState.swift`, `ComputersView.swift`, `BotComputerPage.swift`, the bot editor; Android `core/Screen.kt`, `ComputersView.kt`, `BotComputerTab.kt`, `BotSettingsForm.kt`; desktop `shared/{models,computer-access}.ts`, `renderer/lib/screen-state.ts`, `views/settings/ComputersView.tsx`, `views/computer-access/`, `views/chat/ComputerTab.tsx`, `renderer/demo/story.ts`; TUI `sheets/computer_view.rs`, `view/computer_access.rs`, `view/forms.rs`; translations on every client; `web/content/docs/{computer-use,linux-servers}.mdx` and the site's app views; both `WhatsNew.md`.
- Tests: `ScreenAccessTests.swift`, `ScreenTest.kt`, `BotEditorTest.kt`, `screen-state.test.ts`, `computer-access.test.ts`, `access-onboarding.test.ts`, TUI snapshots; Playwright for each capability from a stand-in host state; Maestro `computer-tab.yaml` on both phones.

**4. Portal backend.** `codync-computer::portal`, used by `codync-screen`; GNOME/KDE computer use without Remote screen switched on; frame pixels for every click (which also fixes the [fractional scaling fault](#a-fault-in-the-current-helper)).

- Files: `host/crates/computer/src/{portal/,input.rs}`; `host/src/screen/{computer,helper,helper_tools,permissions,viewer,mod}.rs`, `host/src/store/schema.rs` (the one-time step); `apps/screen-linux/src/`, split into `control/` and `viewer/`, `a11y.rs` gone, and `Cargo.toml` (depends on the crate by path); `views/computer-access/`.
- Tests: after a host restart (update and kill) on GNOME 46 a bot works with no button and no dialog, on GNOME 42 it gets one notice; a refused restore asks once; Remote screen off ends viewers but not the session; the one-time step (off by hand: bots off and told; on, macOS, X11: untouched; second start: nothing); the portal code against a fake portal on a peer-to-peer zbus connection; a headless GNOME job in CI (below); `x11/capture.rs` stills still shared with viewers.

**5. codync-screen wider (5a) and optional (5b).**

- 5a files: `apps/screen-linux/Cargo.toml` (`gst-webrtc` `v1_22` → `v1_20`), `stream.rs` `send()` (`send_string_full` → `send_string`, which returns no error, so its debug line goes), `stats.rs`'s `a_connected_session_reports_its_selected_pair` (needs 1.22: skip below it, by runtime version), `.github/workflows/{host,screen-linux}.yml` (build on `ubuntu-22.04` and `ubuntu-22.04-arm`, installing `libunwind-dev` by name first: the runner's `libunwind-14-dev` otherwise blocks `libgstreamer1.0-dev`; run the tests on 22.04 and 24.04), [Linux servers](../guides/linux-servers.md) and the "glibc 2.39" lines in [computer use](../features/computer-use.md).
- 5b files: `packaging/install.sh`, `packaging/homebrew/codync-host.rb`, `host/src/update/{install,release}.rs` (`HELPERS`), skipping it with a reason; the archive still carries it. Tests: `host/src/update/tests.rs`, an install on 22.04 and in a container without GStreamer.

**6. Crate release**, once the API has settled: `.github/workflows/computer-crate.yml` like `sandbox-crate.yml`, the mirror, [crate releases](../guides/development.md#crate-releases), `AGENTS.md`; and the last doc pass: [computer use](../features/computer-use.md) and [remote screen](../features/remote-screen.md) take over what stands, this page stays as the record.

## Phase 0: what the spike found

2026-12-19, on `dev` at 529c81da0. Builds and the GNOME 42 runs were on GitHub's runners, from a temporary branch with no secrets and a read-only token, deleted since; GNOME 46 and KDE 5.27 ran headless (virtual monitors) in the existing `codync-linux` VM (24.04, arm64). A script drove the dialogs through the compositor's own debug interface, as a person would click them. No VM was made.

### codync-screen built on Ubuntu 22.04

[Run 50467367095](https://github.com/leepokai/Codync/actions/runs/50467367095): GStreamer 1.20.3, glibc 2.35, libnice 0.1.18, PipeWire 0.3.48, on x86_64 and arm64.

- Only one `v1_22` API was in use (`WebRTCDataChannel::send_string_full`). With `send_string` it compiles on `v1_20`, Clippy passes, and the newest glibc symbol it needs is `GLIBC_2.34`.
- The walk: Xvfb, a stand-in host on screen.sock, a WebRTC viewer in Node; still, answer, connect, a pointer move over the data channel (checked against X), `tune`, at least 60 H.264 frames decoded and their color checked. 5 of 5 on 22.04, and the **same binary** 5 of 5 on 24.04 (GStreamer 1.24.2), both on x64 and arm64, on 26.04 (1.28.2) and in a Debian 12 container (1.22.0).
- The run is red for one reason: `cargo test` on 22.04 is 32 passed, 1 failed, `stats::tests::a_connected_session_reports_its_selected_pair`. GStreamer 1.20's stats have no candidate pair.
- In one early run the first pointer move was lost on both architectures; it didn't come back in the later runs and isn't explained.

### The portals

| | GNOME 42.9 (22.04, [run 50468322888](https://github.com/leepokai/Codync/actions/runs/50468322888)) | GNOME 46 (24.04) | KDE Plasma 5.27.11 (24.04) |
| --- | --- | --- | --- |
| Portal versions: Screenshot, ScreenCast, RemoteDesktop | 2, 4, 1 | 2, 5, 2 | RemoteDesktop 2 |
| Screenshot, `interactive: false` | Asks for **every** shot, even with the permission stored beforehand | Asks once, then never, also after a new login. The approval covers every unsandboxed program of the user, not only Codync. Each shot leaves a file in the home folder | Failed (response 1), cause unknown |
| RemoteDesktop + ScreenCast | One dialog, **no restore token**: asks again for every new session | One dialog, *Allow Remote Interaction* off by default; a restore token, reusable, still good after restarting the shell and the portals | Started at once with no dialog; no restore token, no `position` |
| Clicks land where shown | Yes, 100 % scale, one monitor | Yes on two monitors, in frame pixels (below) | Yes on two monitors, 100 % scale |
| One process reads another's PipeWire fd (`SCM_RIGHTS`, `pipewiresrc fd= path=`) | Yes | Yes, both monitors | No frame, cause unknown |

On GNOME 46 the first click of each new session didn't reach the window. Perhaps a headless seat without a pointer; check it on a real login before phase 4 ships.

### Coordinates

GNOME 46, a 1920×1080 monitor beside a 2560×1600 one:

| Scales | Stream `size` of the second | Frame | Whole-desktop screenshot |
| --- | --- | --- | --- |
| 100 % + 200 %, GNOME's default layout | 2560×1600 | 2560×1600 | physical, matches |
| 100 % + 200 %, fractional scaling on | 1280×800 | 2560×1600 | 6400×2160 |
| 150 % + 200 %, fractional scaling on (first monitor: `size` 1280×720, frame 1920×1080) | 1280×800 | 2560×1600 | 5120×1600 |

Clicks are in frame pixels in every row: (540, 330) on the 200 % monitor reached window point (270, 165). The rule is the same in Mutter's source from 42 to 49 (`meta-screen-cast-monitor-stream.c`). KDE at mixed scales wasn't tested (KWin ignored `--scale` there).

### A fault in the current helper

`codync-screen` sends clicks in the units of the portal's `size` (`portal.rs`, `portal_input.rs`). With GNOME's fractional scaling on, that is the logical size, so by these measurements a click at 200 % lands at half its coordinates, for phone viewers and bots alike. Read from the code against the measured portal, not walked in the app. Phase 4 fixes it; a fix before that scales by frame size over `size`.

### Not tested

- A real login session (physical mouse, GPU, lock screen), hardware encoding (VA-API, NVENC), a real phone against the 22.04 build, TURN and trickle ICE on 1.20, RHEL 9.
- The helper's own portal capture on 22.04 (the walk was on X).
- KDE Plasma 5.24 and 6. From their source only: 5.24 asks every time and keeps nothing; 6.3 restores sessions.
- What a viewer sees when the process holding the portal session dies: inconclusive, no frame came and no error either, but nothing was moving on screen.

## Analytics

- New `computer_capability` (host, when it changes): `feature`, `level`, `reason`, `backend`, `platform`. Shows how many computers run partial or unsupported, and why.
- `computer_refused` (today `bot_off`, `screen_off`) gains the capability `reason` and `backend`.
- `computer_access_finished` gains `step: portal` outcomes from the portal session (`granted`, `denied`, `restoreFailed`), and `remote_screen_finished` the helper's GStreamer version, so sessions on 1.20 (no path known) can be told apart.
- Feature use only, never content; listed in [analytics events](../reference/analytics-events.md).

## Tests

- Unit: the crate's session detection (table of env combinations), the cua line protocol (moved), AT-SPI and UIA readers (moved), portal calls against a fake portal served by zbus on a peer-to-peer connection (no real desktop needed), the capability table; the host's policy tests (plan thread look-only, takeover look-only, type_login, lock) stay where they are.
- Protocol: the fixture tests in the host, `codync-screen` and Swift, in CI.
- Desktop Playwright: the Computers page's two rows from a stand-in host state for each capability; `remote-screen.spec.ts` against the stand-in helper as today.
- Maestro: the two rows on both phones (`computer-tab.yaml` or a new flow), on the computer's own phone locally and the other in CI.
- Linux: X11 with and without `codync-screen` in the `codync-linux` VM (24.04).
- **Headless GNOME in CI**, in `screen-linux.yml`: `gnome-shell --headless --virtual-monitor` with the portals on `ubuntu-22.04` (GNOME 42) and `ubuntu-24.04` (46), a script approving the dialogs. The spike's jobs took about two minutes each. They replace the GNOME VMs this plan asked for: set up once, still and click, restart and restore (46) or ask again (42), fractional scaling, a viewer.
- KDE: headless KWin 5.27 starts and takes clicks, but screenshots and frames failed there, so it isn't a CI check until someone knows why.
- No new VM is needed to build the plan. Only a real desktop shows the rest of [what wasn't tested](#not-tested); those stay manual checks in [computer use](../features/computer-use.md#verification). If VMs are wanted after all: about 0.6 GB of download and an estimated 8 to 10 GB of disk and 4 GB of memory each.
- macOS: the existing manual check (a background app read and clicked, no new permission prompt, takeover mid-task) plus `swift test` on the fixtures.
- Windows: the existing check; the crate moves UIA, so `type_login` into a test site is walked in the UTM VM.

## Risks

1. **GNOME 42 asks again after every host or helper restart**, as today, since it gives no restore token. An update restarts the host, so a bot there can't act until someone is at the computer; the capability (`asksAfterRestart`) and a notice say so.
2. **KDE is the least known.** 5.27 gives no `position`, so its streams can't be placed on one desktop image; stills from each stream's own frame don't need it. Persistence needs Plasma 6, untested.
3. **The helper runs for bots with viewing off.** Remote screen's switch then has to refuse viewers in the host while the helper stays connected, and the status must not read as "someone can watch".

## Decisions

Settled on 2026-12-19. The maintainer decided 1 and 2; 3 and 4 follow this plan's recommendation.

1. **macOS stays as it is**, behavior, permissions and Codync Screen's part of the code: computer use needs Remote screen on there. The host's shared driver code still moves into the crate. Every other system is split as far as it goes.
2. **`codync-screen` keeps the GNOME/KDE portal session**, so nobody approves again, and Remote screen's switch no longer stops bots there. [Why not the host](#gnome-and-kde).
3. **`codync-screen` is built on Ubuntu 22.04** (GStreamer 1.20), unsupported below that; GStreamer isn't bundled.
4. **`codync-computer` isn't published at first** (`publish = false`); once the API settles after phase 4 it gets the same mirror and crate workflow as the other crates.

Still open, until the mockup is agreed: how phase 3 looks, and turning **Use the computer** off once [where Remote screen was off](#when-remote-screen-was-off) (the alternative: leave it on and only say so).
