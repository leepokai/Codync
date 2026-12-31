---
description: Read when you ask why screen.sock's protocol, the capability reasons or the tests of the computer use split are as they are.
---

# Computer use split: protocol, capabilities, clients

The design of [the plan](../computer-use-split.md) around the [architecture](architecture.md), as it was built on 2026-12-19. How it works now is in [what a computer can do](../../features/computer-use/capabilities.md) and [the helper protocol](../../features/remote-screen/helper-protocol.md).

## Contents

- [The screen.sock protocol, defined once](#the-screensock-protocol-defined-once)
- [Capability model](#capability-model)
- [Client changes](#client-changes)
- [Migration, no legacy kept](#migration-no-legacy-kept)
- [Analytics](#analytics)
- [Tests](#tests)
- [Risks](#risks)

## The screen.sock protocol, defined once

**Built.** `host/crates/screen-protocol` (`codync-screen-protocol`, never published) holds every request, reply and notification as Rust types. The host and `codync-screen` both use it, so the two Rust sides can't disagree; there are no second types in `apps/screen-linux`.

- `src/`: a request is a struct with its method and reply type (`Call`), so the host can only ask for what exists and gets the typed answer; `Request` and `Notification` are what the other side reads. ICE candidates and their bounds are here once, for both directions and both programs.
- `fixtures.json`: a message of every kind, with the edge cases. A test reads each through the types and writes it back unchanged, and fails for a method with no fixture.
- `schema.json`: written from the types (`UPDATE_SCHEMA=1 cargo test -p codync-screen-protocol`), unknown fields refused; a test fails when it's old. Only the Swift tests read it.
- `protocol` in `status` (1; a helper that names none, as Codync Screen does, speaks 1). The host treats a helper of another one as having no grants and says so in `host.log`; the [capability model](#capability-model) turns that into a reason people see.
- At run time both sides ignore fields they don't know, so an installed helper with one more field keeps working; the strictness is in the tests.
- Codync Screen's program is unchanged (macOS stays as it is), so it still reads `[String: Any]`. `apps/screen-macos-tests/Tests/ProtocolTests.swift` checks the candidates and refusals it sends against the schema and reads the host's requests from the fixtures. Its `status`, `session` and `stats` are built next to WebRTC and AppKit, outside that package: their fixtures are copies of what it sends, checked by walking the real app. The tests run in `screen-macos.yml`, which like every macOS job runs on release pull requests ([why](../../guides/test-stack/ci-jobs.md#macos-only-on-release-pull-requests)); a change to the crate triggers it there, and `screen-linux.yml` on every pull request.

## Capability model

Each computer reports what it can do, honestly, in the shape of codync-sandbox's `Support` (`Full`, `Partial`, `Unsupported`), with an enum where that has sentences:

```json
"capabilities": [
  {"feature": "computerUse", "level": "partial", "backend": "portal", "reason": "asksAfterRestart"},
  {"feature": "remoteScreen", "level": "unsupported", "reason": "helperMissing", "detail": "gstreamer1.0-nice"}
]
```

- `level`: `full`, `partial`, `unsupported`. `reason`: an enum (Rust `Reason`, never free text), so each client words it in its own language; `detail` only names a package or version.
- Computer use reasons: `needsSetup` (grants or portal not approved yet), `noDisplay`, `noPortal` (Wayland without RemoteDesktop, e.g. a wlroots desktop other than Sway), `driverMissing`, `helperNotRunning` (macOS, GNOME, KDE), `remoteScreenOff` (macOS only), `asksAfterRestart` (partial: the desktop has no restore token, so someone at the computer approves again after every restart: GNOME 42), `noAccessibility` (partial: no AT-SPI or UIA, so type_login refuses). Windows is `full`: administrators' windows are out of reach on every Windows computer, which Computer access says.
- Judged by what the desktop did, not by the portal's `version`: KDE 5.27 says RemoteDesktop version 2 and still gave no restore token and no `position`.
- Reasons of either, where the helper does the work: `helperOutdated` (it speaks another protocol) and the ones below.
- Remote screen reasons: `helperMissing`, `gstreamerMissing`, `systemTooOld`, `notOnWindows` (until the Windows helper), `noDisplay`. Remote screen being switched off is not a capability: `enabled` stays its own field.
- Where: in the host's screen state (`screenStatus`, the `screen` event) beside `enabled` and `computerUse`. `computerUse` stays the live "bots can act now"; `capabilities` says why or why not. Additive, so no `minApp` raise.
- Built in the host (`screen/capability.rs`: one table of rules over plain facts), from `codync-computer` (session detection, driver present, AT-SPI bus) and the helper (connected, `protocol` match, its grants and its `status.portal`: `missing`, `remembered`, `forgotten`), so it is always current in the screen state. The types stay in the host, not the crate: half of them are about the helper and Remote screen.
- The host runs `codync-screen --check` once a minute (`--check x11` while the connected helper shows the X display, where no portal package counts): it names the first missing GStreamer package, and what the dynamic loader prints tells a too old glibc or a missing library. No helper is started for it.

## Client changes

Every client in the same change (iOS, Android, desktop on macOS/Linux/Windows, TUI), plus the website. The look is agreed on an HTML mockup before any of it is written:

- **Computers page / Manage computers / TUI computer view**: two rows per computer, "Computer use" and "Remote screen", each Ready, Partial (reason) or Not available (reason), with the setup action where there is one. Same words everywhere.
- **Bot editor's Use the computer switch**: its note reads the computer-use capability (not the Remote screen switch); off-limits only when computer use is `unsupported`.
- **Computer access setup (desktop)**: on GNOME/KDE the **Choose screen and allow control** step opens the one portal session (`requestScreenPermission {portal}`, to `codync-screen` as today). Remote screen gets its own row: ready, missing helper with the package to install, or not supported here.
- **Viewer**: an `unsupported` remote screen shows the reason instead of trying to connect.
- **Website**: `web/content/docs/computer-use.mdx` (the "Both run through Codync Screen" intro is no longer true on Linux and Windows), `linux-servers.mdx`, and the rebuilt app views and screenshots that show the Computers page or Computer access.

## Migration, no legacy kept

- Built (phase 4): `Backend::Helper` is now `Backend::Portal`. `through_screen()` stays true on GNOME and KDE: `computer_use()` there still needs the helper connected and both grants, and only its `enabled()` condition goes (macOS keeps it). `codync-screen`'s `uiTree`/`openApp` are deleted, not kept for old helpers: they ship in one archive, so an older `codync-screen` only meets a newer host when hand-copied, and then answers everything the host still asks. `protocol` stays 1: raising it would cut off Codync Screen on macOS, which speaks 1 and doesn't change.
- The pixel tool names for the portal backend (`screenshot`, `click`, `type`…) stay as they are today; bots see no change in the tool list.
- [Nobody approves again](approvals.md): the portal session and its token stay with `codync-screen`, the macOS grants with Codync Screen.
- macOS: no change in behavior or permissions; the code that talks to Codync Screen moves inside the host, and the protocol gets types and fixtures.
- Docs: [computer use](../../features/computer-use.md) and [remote screen](../../features/remote-screen.md) are rewritten around the split, [file structure](../../architecture/file-structure.md) gains the crate, [upstream agent bugs](../../upstream-agents/README.md) is unaffected.

## Analytics

- `computer_capability` (Built; host, when it changes): `feature`, `level`, `reason`, `backend`, `platform`. Shows how many computers run partial or unsupported, and why.
- `computer_refused` (today `bot_off`, `screen_off`) also has the `backend` and the capability's reason as `capability` (Built).
- `computer_refused` with `not_granted` (Built) counts bots stopped by a missing approval, `computer_use_turned_off` (Built) the [one-time step](approvals.md#when-remote-screen-was-off). What became of a restored approval is `computer_capability` (`needsSetup` or not).
- `remote_screen_finished` has the helper's `gstreamer` version (Built), so sessions on 1.20 (no path known) can be told apart.
- Feature use only, never content; listed in [analytics events](../../reference/analytics-events.md).

## Tests

- Unit: the crate's session detection (table of env combinations), the cua line protocol (moved), AT-SPI and UIA readers (moved), how the pointer gets to a point at any scale, the capability table; the host's policy tests (plan thread look-only, takeover look-only, type_login, lock) stay where they are.
- Protocol: the fixture tests in the host, `codync-screen` and Swift, in CI.
- Desktop Playwright: the Computers page's two rows from a stand-in host state for each capability; `remote-screen.spec.ts` against the stand-in helper as today.
- Maestro: the two rows on both phones (`computer-tab.yaml` or a new flow), the iPhone's on a Mac's simulator and Android's [in the cloud](../../guides/test-stack/in-the-cloud.md).
- Linux: X11 with and without `codync-screen` in the `codync-linux` VM (24.04).
- **Headless GNOME in CI**, in `screen-linux.yml`: `gnome-shell --headless --virtual-monitor` with the portals on `ubuntu-22.04` (GNOME 42) and `ubuntu-24.04` (46), a script approving the dialogs. The spike's jobs took about two minutes each. They replace the GNOME VMs this plan asked for: set up once, still and click, restart and restore (46) or ask again (42), fractional scaling, a viewer.
- KDE: headless KWin 5.27 starts and takes clicks, but screenshots and frames failed there, so it isn't a CI check until someone knows why.
- No new VM is needed to build the plan. Only a real desktop shows the rest of [what wasn't tested](spike.md#not-tested); those stay manual checks in [computer use](../../features/computer-use.md#verification). If VMs are wanted after all: about 0.6 GB of download and an estimated 8 to 10 GB of disk and 4 GB of memory each.
- macOS: the existing manual check (a background app read and clicked, no new permission prompt, takeover mid-task) plus `swift test` on the fixtures.
- Windows: the existing check; the crate moves UIA, so `type_login` into a test site is walked in the UTM VM.

## Risks

1. **GNOME 42 asks again after every host or helper restart**, as today, since it gives no restore token. An update restarts the host, so a bot there can't act until someone is at the computer; the capability (`asksAfterRestart`) and a notice say so.
2. **KDE is the least known.** 5.27 gives no `position`, so its streams can't be placed on one desktop image; stills from each stream's own frame don't need it. Persistence needs Plasma 6, untested.
3. **The helper runs for bots with viewing off.** Remote screen's switch then has to refuse viewers in the host while the helper stays connected, and the status must not read as "someone can watch".
