# Computer use and remote screen, split

Proposed 2026-12-12, not built; the user agreed to the architecture, the open decisions are at the end. Today one helper, Codync Screen, does two different jobs on Linux and macOS, and the host ties them together with one switch. This plan pulls them apart:

- **A. Computer use**: bots control the computer. Light: one screenshot at a time, click and type, the focused field, a window or accessibility tree.
- **B. Remote screen**: people view and control the computer from a phone or the desktop app. Heavy: live capture, H.264 encoding, WebRTC (GStreamer and PipeWire on Linux, ScreenCaptureKit and VideoToolbox on macOS).

Sources of truth this plan relies on: [computer use](../features/computer-use.md), [remote screen](../features/remote-screen.md), [Linux servers](../guides/linux-servers.md), the user manual's [computer use page](../../web/content/docs/computer-use.mdx), [Windows remote screen](windows-remote-screen.md) (planned), and the code under `host/src/screen/`, `apps/screen-linux/`, `apps/screen-macos/`, `packaging/cua-driver/`.

It builds on the branch `codync/linux-x11-computer-use` (commit eb598d42a, not merged when this was written): X11 and Sway computer use no longer need Remote screen, the host reads type_login's focused field over AT-SPI itself (`host/src/screen/focus_linux.rs`), `through_screen()` says which backends still go through Codync Screen, and every client's `controlReady` is just the host's `computerUse`. Nothing here redoes that work: phase 2 moves what it adds.

## Where things are today

| | macOS | Windows | Linux X11, Sway | Linux GNOME, KDE (Wayland) |
| --- | --- | --- | --- | --- |
| Bot tools come from | cua-driver, started by Codync Screen (`Driver.swift`, `driver` request) so macOS counts it under Codync Screen's grants | cua-driver, started by the host | cua-driver, started by the host | Codync Screen's portal session: `helper_tools.rs` pixel tools (`screenshot`, `click`, `type`…) over screen.sock |
| type_login reads the field with | Codync Screen (`focusedField`, AX) | the host (UI Automation, `focus_windows.rs`) | the host over AT-SPI (branch); Codync Screen on dev | the host over AT-SPI (branch); Codync Screen on dev |
| Computer use needs Remote screen on | yes | no | no (branch); yes on dev | yes |
| Remote screen | Codync Screen (Swift) | none yet | `codync-screen` (Rust + GStreamer) | `codync-screen` |

What ties A to B now:

- `Backend::Helper` (`host/src/screen/computer.rs`): on GNOME and KDE every bot action is a screen.sock request to `codync-screen` (`screenshot`, `input`, `uiTree`, `focusedField`, `openApp` in `apps/screen-linux/src/main.rs`), which holds the only portal session. No helper, no computer use.
- `codync-screen` is built on Ubuntu 24.04 against the system GStreamer 1.22+ (`host.yml`), so it needs glibc 2.39. The host is static musl and runs anywhere; on 22.04 or Debian 12 the helper fails to start, and on GNOME that takes computer use down with it.
- One switch: `computer_use()` is the Remote screen switch (`screen_enabled`), apart from Windows. The branch narrows that to `through_screen()` backends.
- The screen.sock protocol is written down only in the doc comment at the top of `host/src/screen/mod.rs`. On the Rust side it's `serde_json::Value` apart from `Display` and `HelperStatus` (`protocol.rs`); Linux matches strings in `main.rs`; Swift reads `[String: Any]` (`HostLink.swift`). Nothing checks that the three agree, and there is no version handshake (only the `trickle` flag in `status`).
- The OS code for A lives in three places: the cua-driver client and its spawning in `host/src/screen/cua.rs`, UI Automation in `host/src/screen/focus_windows.rs`, AT-SPI in `focus_linux.rs` (branch) and `apps/screen-linux/src/a11y.rs`.

## Target architecture

```
host/
├── crates/computer/            codync-computer: OS only, no Codync logic
└── src/screen/                 Codync policy: tools, plan threads, type_login, lock, capability, viewer sessions
apps/
├── screen-protocol/            screen.sock schema + fixtures, shared by host, Linux and Swift tests
├── screen-linux/               codync-screen: capture, encode, WebRTC only (optional)
└── screen-macos/               Codync Screen: unchanged behavior, still the TCC owner
```

### A: `host/crates/computer` (`codync-computer`)

A crate shaped like `codync-agent`: OS facts and drivers, nothing about bots, threads, logins or switches. Pure Rust plus D-Bus (zbus, ashpd, atspi), so the host stays a static musl binary that runs on any distro, 22.04 included; nothing in it links GStreamer, PipeWire or a glibc-only library.

```
host/crates/computer/src/
├── lib.rs           ComputerBackend, the shared types (Screenshot, PointerEvent, KeyEvent, FocusedField, UiNode)
├── session.rs       what this session is: macOS, Windows, X11, Sway, GNOME/KDE Wayland, none (moved from cua.rs linux_session/x_display, helper.rs graphical_session)
├── capability.rs    Level (full, partial, unsupported) + Reason enums the backends report
├── cua/             cua-driver: client.rs (the line protocol), spawn.rs (beside the host, socket/pipe, env, liveness stdin)
├── portal/          GNOME/KDE Wayland: session.rs (RemoteDesktop + ScreenCast, restore token), screenshot.rs, input.rs
├── atspi/           Linux accessibility: focused field (from focus_linux.rs), tree (from apps/screen-linux/src/a11y.rs)
└── uia/             Windows UI Automation: focused field + fill (from focus_windows.rs)
```

The backends:

| Backend | Where | Screenshot | Input | Focused field / tree |
| --- | --- | --- | --- | --- |
| `cua` | Windows, Linux X11, Sway; macOS through the socket Codync Screen hands over | the driver | the driver | Windows: `uia`; Linux: `atspi`; macOS: Codync Screen's `focusedField` (host policy asks it; AX must run inside the TCC owner) |
| `portal` | GNOME, KDE and other Wayland desktops with xdg-desktop-portal | Screenshot portal (`interactive: false`), PNG read and scaled in Rust | RemoteDesktop portal: absolute pointer against the session's ScreenCast stream id, keysyms | `atspi` |

`ComputerBackend` has the operations every backend has (`capability`, `screenshot`, `pointer`, `key`, `text`, `focused_field`, `tree`, `open_app`). The cua driver's richer surface (window state, element tokens, `set_value`, `invoke_menu`) stays a pass-through (`cua::Client::call(name, args)`), because Codync's tool list for that backend is the driver's own tools; flattening them into the trait would lose what makes background actions work. The host's policy layer picks the tool set per backend, as `computer_tools` does today.

**Screenshot and click coordinates match.** The portal backend's screenshot and its clicks must describe the same pixels. The host opens the ScreenCast session with one stream per monitor (`multiple: true`, the monitor source type) and keeps each stream's position and size (`position`, `size` in the stream properties, in logical pixels). A bot's screenshot is the Screenshot portal's whole-desktop image cropped to one stream's rectangle and scaled to the image size the bot gets (1280 px long edge, as today); a click is mapped back by that same crop and scale and sent with `NotifyPointerMotionAbsolute` on that stream, whose coordinates are logical pixels within the stream. The screenshot result names its monitor, and `click` takes it, so the bot never clicks on a monitor other than the one it saw. Phase 0 checks this on a two-monitor desktop with mixed scales (100 % beside 200 %), where the Screenshot portal's image may be in physical pixels and the stream in logical ones.

**One portal session, owned by the host.** RemoteDesktop absolute pointer motion needs a ScreenCast stream id, and a portal session belongs to the D-Bus connection that made it. So the host opens the one RemoteDesktop + ScreenCast session (one dialog, one restore token, kept in the host's data folder), uses the stream id for bot clicks and never reads the frames itself. When `codync-screen` runs, the host passes it the session's PipeWire fd and node id over screen.sock (`SCM_RIGHTS`, from `OpenPipeWireRemote`), so a viewer needs no second dialog. Viewer input on Linux goes back over screen.sock to the host, which applies it through the same `codync-computer` input code and the same takeover rules; one input path per desktop, not two.

### Policy: `host/src/screen/`

Stays in the host: the `computer` MCP tool list per backend, plan threads look-only, takeover look-only, `type_login`'s site and password-field checks (`login.rs`), the computer lock (`lock.rs`), when computer use is allowed, the capability report, viewer sessions, signaling and quality. `cua.rs`, `focus_windows.rs`, `focus_linux.rs` and `helper_tools.rs` leave; `computer.rs` drops `Backend::Helper` and holds a `Box<dyn ComputerBackend>` (or an enum of the two) from `codync-computer`.

**Computer use no longer depends on Remote screen** wherever the host does the work itself: Windows, Linux X11, Sway, and with this plan GNOME and KDE. Computer use is then allowed by the bot's **Use the computer** switch plus the computer-use capability being ready; Remote screen's switch only decides whether people can view. No new computer-wide switch: the per-bot switch is that decision, and a computer whose owner wants no bot on it simply has none switched on. macOS keeps today's rule (computer use needs Codync Screen running and Remote screen on, see the decisions).

### B: remote screen helpers

- `apps/screen-linux` (`codync-screen`) keeps capture, encoding, WebRTC, signaling, stats, the X11 shared `ximagesrc`, and viewer input parsing. It loses `screenshot`, `input` (as a bot request), `uiTree`, `focusedField`, `openApp`, `a11y.rs`, `portal_input.rs` and its own portal session (it gets the host's fd instead). On a plain X display it still captures with `ximagesrc`; viewer input goes to the host, which uses XTest through `codync-computer`.
- It becomes optional: the host runs fine without it, and the capability says "remote screen: unsupported, helper missing / GStreamer missing (plugin) / too old a system". `install.sh`, Homebrew and `codync-host update` install it when it can run, and skip it with a reason when it can't.
- `apps/screen-macos` keeps its behavior: Screen Recording and Accessibility owner, cua-driver starter, AX focused field, capture and WebRTC. Only its protocol decoding gets a fixture test.

### Why Codync Screen holds the macOS grants

Decided 2026-12-13. On macOS, Codync Screen stays the only holder of Screen Recording and Accessibility; the host never gets them, and the split doesn't move them.

- **Agents' shell commands must not inherit them.** macOS attributes a child process to its responsible app. If the host held the grants, every command an agent runs under it would hold them too: an npm install script calling `screencapture`, or anything posting events, would reach the screen and the keyboard past the host's **Use the computer** switch, plan threads' look-only rule and `type_login`'s checks. With the grants in Codync Screen, the only way to the screen is the host's `computer` tools, which apply those rules.
- **Native APIs.** Capture and encoding use ScreenCaptureKit and VideoToolbox from Swift.
- **The host decides, Codync Screen executes.** Which bot may use the computer, and with which tools, is always the host's policy (`host/src/screen/`); Codync Screen starts the driver and answers requests, and holds no policy of its own.
- **Windows and X11 have no such gate.** Any process of the user can capture the screen and send input there, so the host's rules cover bots using the `computer` tools, not an agent's own shell. Only the planned codync-sandbox can limit that direct access.

**Known gaps: two sockets reach the grants without checking who connects.** Until both are closed, "only through the host's `computer` tools" holds against an agent's commands that capture or post events themselves, not against one that talks to these sockets:

- **The driver socket (open today).** Codync Screen starts cua-driver listening on `$TMPDIR/codync[-dev]-cua/cua.sock` (`Driver.swift`), and the host connects to it directly (`cua.rs`). The folder is private to the user, but every process of the user, an agent's shell included, can connect and call the driver's tools with Codync Screen's grants, past every host rule. This is the larger gap, and it needs its own fix soon rather than waiting for this plan. Ways to close it, to pick in that fix: Codync Screen talks to the driver over a pipe only it holds (if cua-driver can serve on stdin/stdout) and relays the host's calls over screen.sock, or Codync Screen checks the peer of each driver connection by proxying the socket; cua-driver itself has no peer check to turn on.
- **screen.sock (no peer authentication).** `~/.codync/screen.sock` is a user-owned socket (mode 0600), so any process of the same user can connect. An agent could stop the host, bind the socket itself and impersonate the host to Codync Screen, getting the driver socket and the grants' reach.

The fix to plan:

- Both sides of screen.sock check the peer before the first message: on macOS, the peer's code signature (Codync Screen checks that the peer is the signed `codync-host` of the same team, by audit token; the host checks Codync Screen the same way); on Linux, the peer's executable through `SO_PEERCRED` (the host's own `codync-screen` beside it).
- The driver is reachable only through Codync Screen, so that check covers it too.
- codync-sandbox hides `~/.codync` (the socket, the token, the data folder) and the driver's folder from agents.
- The screen.sock check goes with phase 1, since the protocol work already touches both ends of the socket; the driver socket fix goes first, on its own.

### Building codync-screen for more distros

Two ways, to settle in phase 0's spike (decision 3):

1. **Build on Ubuntu 22.04** (glibc 2.35, GStreamer 1.20.3, libnice 0.1.18) with gstreamer-rs's `v1_20` features instead of `v1_22`. Covers 22.04, Debian 12, RHEL 9-era desktops. Costs: whatever `webrtcbin` 1.22 features `stream.rs`/`negotiation.rs` use must work on 1.20 or be gated; DTLS stays 1.2 as today.
2. **Bundle GStreamer** (the plugin subset, AppImage-style beside the binary). Any glibc, but tens of megabytes per architecture, and a GStreamer and OpenSSL whose security updates we then ship ourselves.

Recommendation: 1, falling back to "unsupported, too old a system" below 22.04. The [Windows plan](windows-remote-screen.md) has to bundle GStreamer anyway; if that lands first, its packaging can be measured for Linux too.

## The screen.sock protocol, defined once

`apps/screen-protocol/`:

- `schema.json`: JSON Schema of every request, reply and notification, keyed by `method`, after the split: `status`, `requestPermission` (macOS only after phase 4), `answer`, `candidate`, `tune`, `close`, `closeAll`, `stats`, `session`, plus macOS's `driver` and `focusedField`, and Linux's new `pipewire` (fd hand-over) and `viewerInput`.
- `fixtures/<method>.<case>.json`: one file per message shape, the edge cases included (no `display`, `trickle` missing, an error reply).
- A `protocol` integer in `status`, which the host checks against the range it speaks; a helper outside it gets a "update Codync Screen" status instead of half-working.

Who tests against it:

- Host (`cargo test`): typed serde enums for every message replace `serde_json::Value` in `helper.rs`/`viewer.rs`; a test round-trips every fixture and checks it against the schema (`jsonschema` crate, dev-dependency).
- `codync-screen`: the same fixtures through its own types, in `screen-linux.yml`.
- Swift: `apps/screen-macos-tests` reads the fixtures from the repo (`#filePath`-relative) and decodes them with the Codable types that replace `[String: Any]` in `HostLink.swift`; `screen-macos.yml` runs it. Swift never links Rust.
- `tools/repo-lint.mjs`: every `method` in the schema has at least one fixture, and every fixture names a known `method`.

Fixtures alone only prove that each side reads them, not that what it sends matches them: a field a sender adds without touching the fixtures would pass. So the senders' real output is checked too: the schema forbids unknown fields (`additionalProperties: false`), the Rust types use `deny_unknown_fields` and the Swift tests decode strictly, and each side's tests serialize the messages its own code builds (the host's requests through the same functions `helper.rs` and `viewer.rs` call, the helpers' `status`, replies and notifications through theirs) and validate them against the schema. A field one side adds without the schema then fails its own test, and one added to the schema without a fixture fails the repo lint, so a protocol drift fails CI. The desktop's stand-in helper (`apps/desktop/e2e/screen-helper-stand-in.mjs`) answers from the same fixtures where it can.

## Capability model

Each computer reports what it can do, honestly, the same shape the planned codync-sandbox will use (one list, more features later):

```json
"capabilities": [
  {"feature": "computerUse", "level": "partial", "backend": "portal", "reason": "screenshotAsks"},
  {"feature": "remoteScreen", "level": "unsupported", "reason": "helperMissing", "detail": "gstreamer1.0-nice"}
]
```

- `level`: `full`, `partial`, `unsupported`. `reason`: an enum (Rust `Reason`, never free text), so each client words it in its own language; `detail` only names a package or version.
- Computer use reasons: `needsSetup` (grants or portal not approved yet), `noDisplay`, `noPortal` (Wayland without RemoteDesktop, e.g. a wlroots desktop other than Sway), `driverMissing`, `helperNotRunning` (macOS), `screenshotAsks` (partial: the desktop asks before each screenshot), `noAccessibility` (partial: no AT-SPI or UIA, so type_login refuses), `elevatedWindows` (partial, Windows: admin windows are out of reach).
- Remote screen reasons: `helperMissing`, `gstreamerMissing`, `systemTooOld`, `notOnWindows` (until the Windows helper), `noDisplay`. Remote screen being switched off is not a capability: `enabled` stays its own field.
- Where: in the host's screen state (`screenStatus`, the `screen` event) beside `enabled` and `computerUse`. `computerUse` stays the live "bots can act now"; `capabilities` says why or why not. Additive, so no `minApp` raise.
- Computed by `codync-computer` (session detection, driver present, portal reachable, AT-SPI bus) and the host (helper connected, grants, `protocol` match), recomputed when the helper connects or leaves and when setup finishes.

## Client changes

Every client in the same change (iOS, Android, desktop on macOS/Linux/Windows, TUI), plus the website:

- **Computers page / Manage computers / TUI computer view**: two rows per computer, "Computer use" and "Remote screen", each Ready, Partial (reason) or Not available (reason), with the setup action where there is one. Same words everywhere.
- **Bot editor's Use the computer switch**: its note reads the computer-use capability (not the Remote screen switch); off-limits only when computer use is `unsupported`.
- **Computer access setup (desktop)**: on GNOME/KDE the **Choose screen and allow control** step asks the host to open its portal session (`requestScreenPermission {portal}` goes to the host's portal backend, not the helper). Remote screen gets its own row: ready, missing helper with the package to install, or not supported here.
- **Viewer**: an `unsupported` remote screen shows the reason instead of trying to connect.
- **Website**: `web/content/docs/computer-use.mdx` (the "Both run through Codync Screen" intro is no longer true on Linux and Windows), `linux-servers.mdx`, and the rebuilt app views and screenshots that show the Computers page or Computer access.

## Migration, no legacy kept

- `Backend::Helper`, `helper_tools.rs`, the Linux `through_screen()` branch, and `codync-screen`'s bot requests are deleted, not kept for old helpers: a host with this change and an older `codync-screen` gets the `protocol` mismatch and says to update (they ship in one archive, so this only happens with a hand-copied binary).
- The pixel tool names for the portal backend (`screenshot`, `click`, `type`…) stay as they are today, now served by the host; bots see no change in the tool list.
- The portal restore token moves from `codync-screen`'s state to the host's data folder; the first start after the update asks once more on GNOME/KDE (the old token belongs to the helper's D-Bus identity). Release notes say so.
- macOS: no behavior change; the code that talks to Codync Screen moves inside the host, and the protocol gets types and fixtures.
- Docs: [computer use](../features/computer-use.md) and [remote screen](../features/remote-screen.md) are rewritten around the split, [file structure](../architecture/file-structure.md) gains the crate and `apps/screen-protocol/`, [upstream agent bugs](../upstream-agents/README.md) is unaffected.

## Phases

Each phase is its own PR into `dev`, through after-code-change.

0. **Spike (no product code).** In VMs: GNOME 42 Wayland (Ubuntu 22.04), GNOME 46 (24.04), KDE Plasma 5.24 (Kubuntu 22.04) and Plasma 6. For each: does a non-sandboxed process get a Screenshot portal shot with `interactive: false` without a dialog, once or never; does RemoteDesktop accept `persist_mode` and hand back a working restore token; does absolute pointer motion land where the screenshot showed it, on two monitors with mixed scales; does an `OpenPipeWireRemote` fd passed to another process stream. Build `codync-screen` on 22.04 with `v1_20`. The answers go into this page and settle decisions 2 and 3.
1. **Protocol fixtures.** `apps/screen-protocol/`, typed messages in the host, Linux and Swift tests, the `protocol` number. No behavior change.
2. **The crate.** `host/crates/computer` with `session`, `cua`, `atspi`, `uia`; the host's policy layer uses it. No behavior change; the tests move with the code. `codync-computer` 0.1.0, workspace member, own lints like `codync-agent`.
3. **Capability model.** Host computes and sends `capabilities`; all clients and the TUI show the two rows; user manual updated.
4. **Portal backend.** `codync-computer::portal`, the host-owned portal session, the PipeWire fd hand-over and viewer input forwarding; `Backend::Helper` and `codync-screen`'s bot requests deleted. GNOME/KDE computer use works with `codync-screen` absent.
5. **codync-screen optional and wider.** The build chosen in decision 3, `install.sh`/Homebrew/`codync-host update` skipping it with a reason, the release archive still carrying it.
6. **Crate release** (decision 4) and the last doc pass.

## Analytics

- New `computer_capability` (host, when it changes): `feature`, `level`, `reason`, `backend`, `platform`. Shows how many computers run partial or unsupported, and why.
- `computer_refused` (from the branch) gains the capability `reason` and `backend`.
- `computer_access_finished` gains `step: portal` outcomes from the host's portal session (`granted`, `denied`, `restoreFailed`).
- Feature use only, never content; listed in [analytics events](../reference/analytics-events.md).

## Tests

- Unit: the crate's session detection (table of env combinations), the cua line protocol (moved), AT-SPI and UIA readers (moved), portal calls against a fake portal served by zbus on a peer-to-peer connection (no real desktop needed), the capability table; the host's policy tests (plan thread look-only, takeover look-only, type_login, lock) stay where they are.
- Protocol: the fixture tests in the host, `codync-screen` and Swift, in CI.
- Desktop Playwright: the Computers page's two rows from a stand-in host state for each capability; `remote-screen.spec.ts` against the stand-in helper as today.
- Maestro: the two rows on both phones (`computer-tab.yaml` or a new flow), on the computer's own phone locally and the other in CI.
- Linux VMs, the walk for phases 2, 4 and 5:
  - `codync-jammy` (Ubuntu 22.04, Xvfb + openbox): X11 computer use and type_login with no `codync-screen`; remote screen with the 22.04-built helper.
  - `codync-linux` (24.04): the same on X11, and the portal path in a GNOME Wayland session.
  - A GNOME 42 Wayland VM and a KDE VM (new; phase 0 makes them): portal setup once, bot screenshot and click, restart the host and check no new dialog, viewer with the passed fd.
  - Headless Wayland in CI (`gnome-shell --headless` or `kwin_wayland --virtual` with the portals) only if phase 0 shows the dialogs can be pre-approved; otherwise these stay manual checks listed in [computer use](../features/computer-use.md#verification).
- macOS: the existing manual check (a background app read and clicked, no new permission prompt, takeover mid-task) plus `swift test` on the fixtures.
- Windows: the existing check; the crate moves UIA, so `type_login` into a test site is walked in the UTM VM.

## Risks to check in phase 0

1. **GNOME Screenshot portal without a dialog.** xdg-desktop-portal-gnome skips the dialog for non-interactive shots only when the permission store already says yes, and from portal version 3 on; GNOME 42 may ask on each shot or need a one-time grant. If it asks every time, GNOME 42 is `partial (screenshotAsks)`, and the fallback is reading one frame from the ScreenCast stream, which needs PipeWire (not pure Rust): then a still from `codync-screen` when it's present.
2. **RemoteDesktop restore tokens on GNOME 42.** xdg-desktop-portal-gnome 42 restores ScreenCast sessions; persistent RemoteDesktop sessions landed upstream in mid-2023 (xdg-desktop-portal "remote-desktop: Add persistent sessions"), after 22.04's GNOME. On 22.04 that likely means the dialog after every host restart; the capability says so (`needsSetup` after a restart) and setup reopens it. Tokens are single-use: the host saves the new one after every start.
3. **KDE.** Plasma's RemoteDesktop gained persistence in version 2 of its portal, with reported bugs (no persistence across reboots, a token given when restore was unchecked). Screenshot behavior differs from GNOME. Test Plasma 5.24 and 6.
4. **Sway viewer input.** xdg-desktop-portal-wlr has ScreenCast but no RemoteDesktop; how `codync-screen` takes viewer input on Sway today has to be checked before the host takes it over (cua-driver's Wayland path, or virtual pointer/keyboard protocols).
5. **fd passing.** Passing the PipeWire remote fd to another process works by design (it's how Flatpak apps get it), but has to be walked with `pipewiresrc fd=`.
6. **Two processes, one session.** If the host restarts while a viewer is streaming, the portal session dies with it and the stream stops; acceptable (the host restart already ends viewer sessions), but the viewer must say why.

## Decisions for the user

1. **macOS keeps "computer use needs Remote screen on"?** Recommended: yes for this plan, as agreed (Mac behavior unchanged). A follow-up can let Codync Screen run as the TCC owner with viewing off. Otherwise: decouple macOS too in phase 3.
2. **Who owns the GNOME/KDE portal session.** Recommended: the host (one dialog, computer use without `codync-screen`), passing the PipeWire fd to `codync-screen` for viewers. Otherwise: each its own session (two dialogs on first setup, simpler code).
3. **How codync-screen reaches more distros.** Recommended: build it on Ubuntu 22.04 (GStreamer 1.20), unsupported below that. Otherwise: bundle GStreamer (any distro, much larger download, our own security updates).
4. **Publish codync-computer to crates.io like codync-agent?** Recommended: not at first (`publish = false`) until the API settles after phase 4, then the same mirror and crate workflow as the other three. Otherwise: publish from phase 2.
