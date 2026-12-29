---
description: Read when you ask why computer use and remote screen are two things, or why a screen permission sits where it does. How both work now is on their feature pages.
status: building
updated: 2026-12-28
---

# Computer use and remote screen, split

Everything but the release of the crate is built. How it works now: [computer use](../features/computer-use.md), [what a computer can do](../features/computer-use/capabilities.md), [keeping approvals](../features/computer-use/approvals.md) and [remote screen](../features/remote-screen.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Where things were before this plan](#where-things-were-before-this-plan)
- [Phases](#phases)

## Goal

One helper, Codync Screen, did two different jobs on Linux and macOS, and the host tied them together with one switch. This plan pulled them apart:

- **A. Computer use**: bots control the computer. Light: one screenshot at a time, click and type, the focused field, a window or accessibility tree.
- **B. Remote screen**: people view and control the computer from a phone or the desktop app. Heavy: live capture, H.264 encoding, WebRTC (GStreamer and PipeWire on Linux, ScreenCaptureKit and VideoToolbox on macOS).

Reached when a bot works on GNOME and KDE with Remote screen off, every client says of each computer what it can do and why not, and no update makes an existing user approve again.

## Decided

The plan was proposed on 2026-12-12 and approved in full on 2026-12-19. Of the four numbered ones, 1 and 2 were decided as they stand; 3 and 4 follow the plan's recommendations.

- 2026-12-12: Operating the computer is a crate of its own, `codync-computer`: OS facts and drivers, nothing about bots, logins or switches, pure Rust plus D-Bus. Why: the host stays a static musl binary that runs on any distro, and the OS code for it lived in several places ([architecture](computer-use-split/architecture.md)).
- 2026-12-12: No new computer-wide switch: a bot's **Use the computer** decides, and Remote screen's switch only whether people can view. Why: the per-bot switch is that decision already, and a computer whose owner wants no bot on it has none switched on.
- 2026-12-12: cua-driver stays a pass-through. Why: Codync's tool list is the driver's own, and flattening it into a few operations would lose what makes background actions work.
- 2026-12-12: screen.sock's messages are defined once, as Rust types with fixtures and a schema. Why: they stood only in a doc comment, with nothing checking that the host, Linux and Swift agree ([protocol](computer-use-split/design.md#the-screensock-protocol-defined-once)).
- 2026-12-12: Each computer reports what it can do as a level with a reason from an enum, never free text. Why: each client words it in its own language ([capability model](computer-use-split/design.md#capability-model)).
- 2026-12-13: On macOS, Codync Screen stays the only holder of Screen Recording and Accessibility. Why: held by the host, they would pass to every command an agent runs ([all reasons](computer-use-split/architecture.md#why-codync-screen-holds-the-macos-grants)).
- 2026-12-19: **1. macOS stays as it is**, behavior, permissions and Codync Screen's part of the code: computer use needs Remote screen on there. The host's shared driver code still moves into the crate, and every other system is split as far as it goes. Why: nothing about macOS should change for the user, and whatever macOS ties a permission to stays where it is.
- 2026-12-19: **2. `codync-screen` keeps the GNOME/KDE portal session**, and Remote screen's switch no longer stops bots there. Why: nobody approves again. It replaced this plan's first recommendation, the host holding the session, which would cost new approvals for stills and win nothing on GNOME 42 ([GNOME and KDE](computer-use-split/approvals.md#gnome-and-kde)).
- 2026-12-19: **3. `codync-screen` is built on Ubuntu 22.04** (GStreamer 1.20), unsupported below glibc 2.34; GStreamer isn't bundled. Why: one binary runs on 22.04, 24.04, 26.04 and Debian 12, while a bundle adds tens of megabytes and security updates of our own ([for more distros](computer-use-split/architecture.md#building-codync-screen-for-more-distros)).
- 2026-12-19: **4. `codync-computer` isn't published at first** (`publish = false`). Once the API settles after phase 4 it gets the same mirror and crate workflow as the other crates. Why: the API should settle first.
- 2026-12-19: An update never makes an existing user approve again where the desktop can remember the approval, and where it can't, the user is told. Why: until someone at the computer approves, bots there can't work ([nobody approves again](computer-use-split/approvals.md)).
- 2026-12-19: Where Remote screen had been turned off by hand on GNOME or KDE, **Use the computer** is turned off once for the bots that had it, with a notice in each one's chat. Why: the split loosens a switch people already set, and nobody should get that silently.
- 2026-12-19: A bot's still is one frame of the ScreenCast stream its clicks go to, not the Screenshot portal's image cropped by stream. Why: with fractional scaling the two have different scales, and KDE 5.27 gives no position to crop by ([coordinates](computer-use-split/spike.md#coordinates)).
- 2026-12-19: There is no common backend type: the host and `codync-screen` each use the modules they need. Why: `codync-screen` is the only holder of a portal session, and the host has no use for that code.
- 2026-12-19: What a desktop can do is judged by what it did, not by its portal's version. Why: KDE 5.27 says RemoteDesktop version 2 and still gave no restore token.
- 2026-12-19: `protocol` stays 1, and the calls phase 4 took out aren't kept for old helpers. Why: raising it would cut off Codync Screen on macOS, which speaks 1 and doesn't change.
- 2026-12-19: On GStreamer 1.20 the session's real path stays unknown. Why: its `webrtcbin` names no candidate pair, and the host then keeps its first guess.
- 2026-12-19: Computer use and Remote screen each get their row in every client, as the agreed mockup of phase 3 shows them. Why: not recorded.
- 2026-12-19: `codync-screen` is installed also where it can't run. Why: it is what says why it can't, and a GStreamer installed later makes it work without a second install.
- 2026-12-19: GNOME is tested headless in CI, not in VMs of our own. Why: the spike's jobs took about two minutes each and need no login or monitor.

## Parts

| Part | State | Pull request |
|---|---|---|
| 0. Spike | built | #1298 |
| 1. Protocol types and fixtures | built | #1306 |
| 5a. Build `codync-screen` on Ubuntu 22.04 | built | #1308 |
| 2. The crate `codync-computer` | built | #1322 |
| 3. Capability model and its two rows in every client | built | #1325 |
| 4. Portal backend: bots on GNOME and KDE with Remote screen off | built | #1333 |
| 5b. `codync-screen` optional | built | #1335 |
| 6. Last doc pass | built | #1337 |
| 6. Release of the crate, once its API has settled | open | |

## Open decisions

None.

## Not doing

- Computer use on macOS with Remote screen off: decision 1.
- Remote screen on Windows: [a plan of its own](windows-remote-screen.md).
- Keeping `codync-screen` alive across host restarts, which would spare GNOME 42 its dialog: it would have to accept a host that isn't its parent, which is what the [peer check](../features/remote-screen.md#who-is-on-screensock) rests on.
- KDE in CI: headless KWin 5.27 starts and takes clicks, but screenshots and frames failed there, cause unknown.

## Where things were before this plan

| | macOS | Windows | Linux X11, Sway | Linux GNOME, KDE (Wayland) |
| --- | --- | --- | --- | --- |
| Bot tools come from | cua-driver, run by Codync Screen on pipes only it holds (`Driver.swift`, relayed as `driverTools`/`driverCall`) so macOS counts it under Codync Screen's grants | cua-driver, started by the host | cua-driver, started by the host | Codync Screen's portal session: `helper_tools.rs` pixel tools (`screenshot`, `click`, `type`…) over screen.sock |
| type_login reads the field with | Codync Screen (`focusedField`, AX) | the host (UI Automation) | the host over AT-SPI | the host over AT-SPI |
| Computer use needs Remote screen on | yes | no | no | yes |
| Remote screen | Codync Screen (Swift) | none yet | X11: `codync-screen` (Rust + GStreamer). Sway: none with xdg-desktop-portal-wlr alone, which has no RemoteDesktop portal (`portal.rs` asks for it; read from the code, not run) | `codync-screen` |

What ties A to B now:

- `Backend::Helper` (`host/src/screen/computer.rs`): on GNOME and KDE every bot action is a screen.sock request to `codync-screen` (`screenshot`, `input`, `uiTree`, `openApp` in `apps/screen-linux/src/main.rs`), which holds the only portal session. No helper, no computer use.
- `codync-screen` was built on Ubuntu 24.04, so on 22.04 or Debian 12 it didn't start, and on GNOME that took computer use down with it. Fixed by phase 5a.
- One switch on macOS, GNOME and KDE: where `through_screen()` is true, `computer_use()` needs the Remote screen switch (`screen_enabled`).
- The screen.sock protocol was written down only in a doc comment, with nothing checking that the host, Linux and Swift agree. Fixed by [phase 1](computer-use-split/design.md#the-screensock-protocol-defined-once).
- The OS code for A lived in several places in the host and `codync-screen`; the crate has it now (phases [2 and 4](#phases)).

Detail pages: the [architecture](computer-use-split/architecture.md), [nobody approves again](computer-use-split/approvals.md), [protocol, capabilities, clients, analytics, tests and risks](computer-use-split/design.md), and [what the spike found](computer-use-split/spike.md).

Already in `dev` when it started, so no phase did it again:

- X11 and Sway computer use without Codync Screen, `type_login` reading the field in the host over AT-SPI, every client's `controlReady` being the host's `computerUse` (#960).
- Both ends of screen.sock checking the other, and no driver socket on macOS (2.62.0, #962): Codync Screen relays `driverTools`/`driverCall`.
- One driver session per bot (#1007).

## Phases

Each phase is its own PR into `dev`, through after-code-change, built in this order; the whole plan is built, none of it left as a follow-up. `host/src/screen/` and `apps/screen-*` are the full [tier](../guides/after-code-change/tiers-and-tests.md#tiers) (the macOS and Linux Playwright suites here, Windows in CI), so every phase but 0 walks all three systems.

| PR | Phase | Waits for | Risk |
| --- | --- | --- | --- |
| – | 0. Spike | done, below | – |
| 1 | 1. Protocol types and fixtures (Built) | nothing | Low: no behavior change |
| 2 | 5a. Build `codync-screen` on 22.04 (Built) | nothing | Low to medium: the release binary changes for every Linux user; hardware encoders weren't covered by the spike |
| 3 | 2. The crate (Built) | 1 | Medium: code moves on three systems; `type_login` is a security check and must refuse exactly what it refuses now |
| 4 | 3. Capability model + UI (Built) | 2, the mockup agreed | Medium: every client plus the website; wrong words more likely than wrong behavior |
| 5 | 4. Portal backend (Built) | 2, 5a | High: GNOME/KDE, few machines to test on |
| 6 | 5b. `codync-screen` optional (Built); 6. crate release: not now ([decision 4](#decided)) | 4 | Low |

**0. Spike (done 2026-12-19, no product code).** [What it found](computer-use-split/spike.md).

**1. Protocol types and fixtures (Built).** [The protocol, defined once](computer-use-split/design.md#the-screensock-protocol-defined-once).

**2. The crate (Built).** `host/crates/computer` has `session`, `cua`, `atspi` and `uia`; `input` and `portal` come with the phases that need them. The host keeps `session(bot)`, the policy and, on macOS, the relay: its `Screen` implements the crate's `Driver` trait over screen.sock. The trait has the two calls a driver answers (`list`, `call`) instead of one method with free parameters, so the crate needs no protocol type and a daemon and a relay look the same to it. No file under `apps/screen-macos/` changed.

- Security checks and their tests after the move: both ends of screen.sock (`screen/peer.rs`, `apps/screen-linux/src/peer.rs`, `apps/screen-macos-tests`); the driver's endpoint, only this user's (`cua/daemon.rs`); **Use the computer** and plan threads (`screen/computer.rs`); takeover and one bot at a time (`screen/lock.rs`); `type_login`'s site and password-field checks (`screen/login.rs`) and what makes a field unreadable (`atspi/focus.rs`, `atspi/page.rs`, `atspi/tree.rs`).

**3. Capability model (Built).** Host computes and sends `capabilities`; all clients and the TUI show the two rows; user manual updated.

- Files: `host/src/screen/{computer,mod,protocol,permissions}.rs`, `host/src/screen/capability.rs`; iOS `ScreenState.swift`, `ComputersView.swift`, `BotComputerPage.swift`, the bot editor; Android `core/Screen.kt`, `ComputersView.kt`, `BotComputerTab.kt`, `BotSettingsForm.kt`; desktop `shared/{models,computer-access}.ts`, `renderer/lib/screen-state.ts`, `views/settings/ComputersView.tsx`, `views/computer-access/`, `views/chat/ComputerTab.tsx`, `renderer/demo/story.ts`; TUI `sheets/computer_view.rs`, `view/computer_access.rs`, `view/forms.rs`; translations on every client; `web/content/docs/{computer-use,linux-servers}.mdx` and the site's app views; both `WhatsNew.md`.
- Tests: `ScreenAccessTests.swift`, `ScreenTest.kt`, `BotEditorTest.kt`, `screen-state.test.ts`, `computer-access.test.ts`, `access-onboarding.test.ts`, TUI snapshots; Playwright for each capability from a stand-in host state; Maestro `computer-tab.yaml` on both phones.

**4. Portal backend (Built).** `codync-computer::portal`, used by `codync-screen`; GNOME/KDE computer use without Remote screen switched on; frame pixels for every click (which also fixes the [fractional scaling fault](computer-use-split/spike.md#a-fault-in-the-helper-before-phase-4)).

- Where: `host/crates/computer/src/{portal/,input.rs,atspi/ui_tree.rs}`; `host/src/screen/{computer,helper,portal_tools,once_off,permissions,viewer}.rs`; `apps/screen-linux/src/` as `control/`, `viewer/` and `source.rs`; Computer access on the desktop.
- Differs from the first design: the one-time step runs when the host first sees a GNOME or KDE session with this version, not in `store/schema.rs`, which can't know the desktop; the portal code is tested against a real headless GNOME instead of a fake portal; setting up from Computer access starts the helper for it even with Remote screen off and no bot using the computer.
- Tests: a call while the approval is restored, without one (one notice) and with one; the one-time step (off by hand: bots off and told; on or never chosen: untouched; second start: nothing); the capability table with Remote screen off; viewers refused while the helper runs for bots; `apps/screen-linux/e2e/gnome.py` in CI on GNOME 42 and 46.

**5. codync-screen wider (5a) and optional (5b).**

- 5a (Built): releases build `codync-screen` on `ubuntu-22.04` and `ubuntu-22.04-arm` with gstreamer-webrtc's `v1_20`, and `screen-linux.yml` tests it on 22.04 and 24.04. `send_string` replaced the one 1.22 call, so a failed reply on the data channel is no longer logged; the test of the selected pair is skipped below 1.22.
- 5b (Built): `install.sh` runs the installed helper's `--check` and says what Remote screen lacks here (the package, GStreamer itself, or a newer system) without failing (`tools/install-sh-test.mjs`); Homebrew says it in its caveats; an update already went on without a helper in the archive or one it couldn't replace. Skipping the install where it can't run, the first idea, would have hidden the reason from the apps and needed a second install once GStreamer is there.

**6. Crate release**, once the API has settled: `.github/workflows/computer-crate.yml` like `sandbox-crate.yml`, the mirror, [crate releases](../guides/development/releases.md#crate-releases), the crates [versioning](../guides/versioning.md#which-bump) and `host/AGENTS.md` list; and the last doc pass: [computer use](../features/computer-use.md) and [remote screen](../features/remote-screen.md) take over what stands, this page stays as the record.
