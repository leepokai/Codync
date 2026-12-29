---
description: Read when you ask why computer use is a crate of its own, or why Codync Screen holds the macOS grants. The design of the computer use split.
---

# Computer use split: the architecture

The design of [the plan](../computer-use-split.md), approved and built on 2026-12-19. It names files as planned; where they are now is in [file structure](../../architecture/file-structure.md), and how it works now in [computer use](../../features/computer-use.md) and [remote screen](../../features/remote-screen.md).

## Contents

- [Target architecture](#target-architecture)
- [A: `host/crates/computer` (`codync-computer`)](#a-hostcratescomputer-codync-computer)
- [Policy: `host/src/screen/`](#policy-hostsrcscreen)
- [B: remote screen helpers](#b-remote-screen-helpers)
- [Why Codync Screen holds the macOS grants](#why-codync-screen-holds-the-macos-grants)
- [Building codync-screen for more distros](#building-codync-screen-for-more-distros)

## Target architecture

```
host/
├── crates/computer/            codync-computer: OS only, no Codync logic
├── crates/screen-protocol/     screen.sock's messages, used by the host and codync-screen, checked by the Swift tests (Built)
└── src/screen/                 Codync policy: tools, plan threads, type_login, lock, capability, viewer sessions
apps/
├── screen-linux/               codync-screen: viewers everywhere; on GNOME/KDE also the portal session, bot stills and input
└── screen-macos/               Codync Screen: unchanged behavior, still the TCC owner
```

## A: `host/crates/computer` (`codync-computer`)

A crate shaped like `codync-agent`: OS facts and drivers, nothing about bots, threads, logins or switches. Pure Rust plus D-Bus (zbus, ashpd, atspi), so the host stays a static musl binary that runs on any distro, 22.04 included; nothing in it links GStreamer, PipeWire or a glibc-only library.

```
host/crates/computer/src/
├── lib.rs           the shared types (PointerEvent, KeyEvent, FocusedField, UiNode)
├── session.rs       what this session is: macOS, Windows, X11, Sway, GNOME/KDE Wayland, none (moved from cua.rs linux_session/x_display, helper.rs graphical_session)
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
| `portal` | GNOME, KDE and other Wayland desktops with the RemoteDesktop and ScreenCast portals | one frame of the session's stream, from `codync-screen`, which holds the session ([decision 2](../computer-use-split.md#decided)) | RemoteDesktop portal: absolute pointer on the session's ScreenCast stream, keysyms | `atspi` |

**macOS uses the same client code**, and nothing about it changes for the user. Only the host's side of the code moves; whatever macOS ties a permission to stays where it is.

| Moves into `codync-computer` | Stays in the host | Stays in Codync Screen (Swift), unchanged |
| --- | --- | --- |
| The tool list and its fallback (`cua_tools.json`, `offered`, `read_only`, `tools`, `listed_tool`) | The screen.sock connection and both peer checks (`helper.rs`, `peer.rs`) | Starting cua-driver and holding its pipes (`Driver.swift`) |
| Result shaping (`agent_content`), the call timeout, putting a session id into a call | Which session a bot gets (`session(bot)`), **Use the computer**, plan threads, the lock, the Remote screen rule | The Screen Recording and Accessibility grants |
| The trait a driver connection implements (`Driver`: list, call) | Its implementation over `driverTools`/`driverCall`; `requestPermission` | Reading the focused field (AX), capture, WebRTC, input |
| The `FocusedField` type and reading one from `focusedField`'s reply | `type_login`'s checks (`login.rs`) | Checking that its host is ours (`PeerIdentity.swift`) |

The trait exists because the crate can't depend on the host; it knows no policy.

**Who calls what.** There is no common backend type: each side uses the modules it needs.

- The host uses `session`, `capability`, `cua` (macOS, Windows, X11, Sway), `atspi` and `uia`. On GNOME and KDE it sends a bot's still and input to `codync-screen` over screen.sock, as today, and reads the tree and the focused field itself.
- `codync-screen` uses `input` and `portal`, the latter behind a crate feature so the host doesn't build it. It is the only holder of a portal session.

The cua driver stays a pass-through (`cua::Client::call(session, name, args)`), because Codync's tool list for it is the driver's own tools (window state, element tokens, `set_value`, `invoke_menu`); flattening them into a few operations would lose what makes background actions work. The host's policy layer picks the tool set per backend, as `computer_tools` does today.

**Screenshot and click coordinates match.** A still for a bot is **one frame of the same ScreenCast stream its clicks go to**, scaled to 1280 px on the long edge as today. `NotifyPointerMotionAbsolute` takes pixels of that frame on GNOME, so one scale factor maps a click back, at any monitor scale. The plan's first idea, cropping the Screenshot portal's whole-desktop image by each stream's `position` and `size`, doesn't hold: with fractional scaling on, GNOME 46 gives the stream's `size` in logical pixels, takes clicks in frame pixels, and draws the whole-desktop image at a third scale ([measured](spike.md#coordinates)); KDE 5.27 gives no `position` at all. The screenshot result names its monitor, and `click` takes it, so the bot never clicks on a monitor other than the one it saw.

**One portal session, one dialog, held by `codync-screen`** as today, so nobody approves again. The host runs it while Remote screen is on **or** a bot may use the computer, and turning Remote screen off only ends and refuses viewers: it doesn't stop the helper, which would end the session. `codync-screen` links `codync-computer` for the session and input code, so the code exists once. A bot on GNOME or KDE needs `codync-screen` and GStreamer's PipeWire plugin, which phase 5's 22.04 build makes available from Ubuntu 22.04 and Debian 12 on.

Not chosen: the host holding the session and passing its PipeWire fd to `codync-screen`, which this plan first recommended. The fd does stream in another process, but the host can't read a frame itself (a PipeWire client isn't pure Rust, and the host is a static musl binary), so its stills would come from the Screenshot portal: a second approval on GNOME 46, a dialog for every shot on GNOME 42, and a scale it would have to learn elsewhere.

## Policy: `host/src/screen/`

Stays in the host: the `computer` MCP tool list per backend, plan threads look-only, takeover look-only, `type_login`'s site and password-field checks (`login.rs`), the computer lock (`lock.rs`), when computer use is allowed, the capability report, viewer sessions, signaling and quality. `cua.rs` (all but a bot's session name), and `focus_windows.rs`, `focus_linux.rs` and `focus_tree.rs`, leave for the crate. `helper_tools.rs` stays as the portal backend's tool list (names, schemas, the 1280 px scale) and loses what `codync-computer` does.

**Computer use no longer depends on Remote screen** on Windows, Linux X11 and Sway (built, #960), and with this plan on GNOME and KDE too, where the helper also runs for bots while viewing is off. That loosens a switch people already set, so [nobody gets it silently](approvals.md#when-remote-screen-was-off). Computer use is then allowed by the bot's **Use the computer** switch plus the computer-use capability being ready; Remote screen's switch only decides whether people can view. No new computer-wide switch: the per-bot switch is that decision, and a computer whose owner wants no bot on it simply has none switched on. macOS keeps today's rule (computer use needs Codync Screen running and Remote screen on).

## B: remote screen helpers

- `apps/screen-linux` (`codync-screen`) keeps capture, encoding, WebRTC, signaling, stats, the X11 shared `ximagesrc`, viewer input parsing and letting go of a leaving viewer's held buttons (`Held`, `release_held` in `main.rs`). `uiTree`, `openApp` and `a11y.rs` leave for `codync-computer::atspi` in the host.
  - Its modules split the same way: `control/` (the portal session, a bot's still, input; calls into `codync-computer::{portal,input}`) and `viewer/` (capture pipelines, encoding, WebRTC, signaling, stats). `control/` doesn't use `viewer/`; both take frames from one small `source` module. `screenshot` and `input` stay requests, typed by the protocol.
- It becomes optional everywhere but on GNOME and KDE: the host runs fine without it, and the capability says "remote screen: unsupported, helper missing / GStreamer missing (plugin) / too old a system". `install.sh`, Homebrew and `codync-host update` put it beside the host all the same (Built): it is what says why it can't run, and a GStreamer installed later makes it work without installing Codync again. `install.sh` says what is missing, and that it is optional.
- `apps/screen-macos` keeps its behavior: Screen Recording and Accessibility owner, cua-driver starter, AX focused field, capture and WebRTC. Only its protocol decoding gets a fixture test.

## Why Codync Screen holds the macOS grants

Decided 2026-12-13. On macOS, Codync Screen stays the only holder of Screen Recording and Accessibility; the host never gets them, and the split doesn't move them.

- **Agents' shell commands must not inherit them.** macOS attributes a child process to its responsible app. If the host held the grants, every command an agent runs under it would hold them too: an npm install script calling `screencapture`, or anything posting events, would reach the screen and the keyboard past the host's **Use the computer** switch, plan threads' look-only rule and `type_login`'s checks. With the grants in Codync Screen, the only way to the screen is the host's `computer` tools, which apply those rules.
- **Native APIs.** Capture and encoding use ScreenCaptureKit and VideoToolbox from Swift.
- **The host decides, Codync Screen executes.** Which bot may use the computer, and with which tools, is always the host's policy (`host/src/screen/`); Codync Screen starts the driver and answers requests, and holds no policy of its own.
- **Windows and X11 have no such gate.** Any process of the user can capture the screen and send input there, so the host's rules cover bots using the `computer` tools, not an agent's own shell. Only [codync-sandbox](../../features/codync-sandbox.md) can limit that direct access.

**Who can reach the grants (Built in 2.62.0).** Both sockets that once let any process of the user act with Codync Screen's grants are closed: Codync Screen runs cua-driver on pipes only it holds and relays the host's `driverTools`/`driverCall`, and both ends of screen.sock check the peer before the first message (macOS: the code signature from the audit token, Codync's team as `codync-host` or Codync Screen; Linux: `SO_PEERCRED`, the host's own child and the helper's own parent). How it works and what's left (a process that can write `~/.codync` itself, which codync-sandbox hides): [who can reach the driver](../../features/computer-use.md#who-can-reach-the-driver), [who is on screen.sock](../../features/remote-screen.md#who-is-on-screensock). Phase 1 kept these checks when the protocol moved to its crate; the table above shows the macOS relay.
## Building codync-screen for more distros

1. **Build on Ubuntu 22.04** (glibc 2.35, GStreamer 1.20.3) with gstreamer-rs's `v1_20` features instead of `v1_22`. **Proven** for a plain X display with software encoding ([results](spike.md#codync-screen-built-on-ubuntu-2204)): one binary runs on 22.04, 24.04, 26.04 and Debian 12. The only 1.22 call in the helper is one data-channel send. Cost: on GStreamer 1.20 `webrtcbin`'s stats name no candidate pair, so on 22.04 itself the host never learns a session's real path and keeps its first guess (LAN, or remote when TURN was handed out).
2. **Bundle GStreamer** (the plugin subset, AppImage-style beside the binary). Any glibc, but tens of megabytes per architecture, and a GStreamer and OpenSSL whose security updates we then ship ourselves. Not tried.

Decided: 1, falling back to "unsupported, too old a system" below glibc 2.34 (what the 22.04 binary needs). The [Windows plan](../windows-remote-screen.md) has to bundle GStreamer anyway; if that lands first, its packaging can be measured for Linux too.
