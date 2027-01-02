# Desktop app (macOS, Linux and Windows)

Codync's computer-side app is one Electron app in `apps/desktop/` for macOS, Linux and Windows. It
replaced the SwiftUI Mac app (`apps/macos/`) and the GTK 4 Linux app (`apps/linux/`) in 2.7.0.
The iPhone app stays native SwiftUI; its package moved from `kit/` into `apps/ios/Kit/`.

The desktop, iPhone and terminal clients page a conversation's history on their own;
reaching the end of a history response determines when there are no earlier messages.
On the desktop, an earlier page keeps the row the reader was at in place, with up to 40 older rows above it
(`views/chat/chat-pages.ts`: a time separator the page took away stands for the row after it, and a row the page
joined, such as a conversation's capsule or a routine's runs, is found by the messages it holds); a page that
took the row away entirely falls back to the newest 40 rows and goes to Error tracking (`EarlierPageLostRow`, mechanism `chat-load-earlier`, the
row's kind as its value).

## Why

- **The chat was too slow.** Long transcripts with Markdown, variable-height rows and
  streaming replies are where SwiftUI's lazy stacks struggle: scrolling and following a reply
  as it streams needed an AppKit scroll view with hand-managed row hosting to stay usable. A
  browser engine lays out and scrolls long text natively.
- **Two desktop apps were too much to keep in step.** Every UI change had to land in SwiftUI
  and in GTK. One TypeScript app now covers macOS, Linux and Windows.
- The iPhone app has no such alternative and keeps SwiftUI, so `kit/` lost its second
  platform and became the iPhone app's own package.

## Layout

| Path | |
|---|---|
| `src/main/` | Main process: host service (`host-controller.ts`), loopback HTTP/SSE proxy (`host-proxy.ts`), menu bar/tray, windows, account sign-in (Clerk Frontend API, `account.ts`), cloud API and device key (`cloud.ts`), updates (`updates.ts`, macOS's installer job in `ship-it.ts`), SSH tunnels (`ssh.ts`), Codync Screen agent (`screen.ts`), on-device speech (`speech.ts`) and its [voice input shortcut](../features/voice-call.md#voice-input-shortcut) (`voice-shortcut.ts`), browser sign-in callbacks (`auth.ts`), the [notch island](../features/notch-island.md) window (`island.ts`), what a right-click in a text field found, for [its menu](../design/ui-conventions.md#text-fields-right-click-menu-desktop) (`text-menu.ts`), system notifications for host alerts (`notifications.ts`, [desktop notifications](../design/push-and-live-activity.md#desktop-app)), [error tracking](../features/analytics.md#error-tracking) (`error-reports.ts`) and reloading a crashed window (`renderer-recovery.ts`) |
| `src/preload/` | The `window.codync` bridge (types in `src/shared/ipc.ts`) |
| `src/renderer/store/` | `BotStore` (port of kit's; `bot-store.ts` actions over `bot-sync.ts` events stream and `bot-mirror.ts` state; the events that came in while the window was busy are applied together and drawn once, `client/event-batch.ts`, so bots that write faster than the window draws never pile up), `AppModel` (window state, approvals), `CloudModel` (claims, cloud default), `AccountSession`, `ScreenSession` (another computer's screen over WebRTC, `screen-session.ts`) |
| `src/renderer/components/` | Design system: controls, overlays (sheets, dialogs, menus), SF Symbol icons, character avatars, thinking orbs. Their behavior (focus trap and return, keyboard navigation, Escape and outside-click dismissal, anchored positioning, ARIA) is [Base UI](https://base-ui.com)'s (`@base-ui/react`): `Sheet` and `Dialog` are its `Dialog`, `AnchoredMenu` its `Menu` (with `FilterProvider` for a searchable one, `SubmenuRoot` for a submenu beside a row), `AnchoredPanel` (a panel of its own beside an anchor) its `Popover`, `Switch` its `Switch`, `SegmentedChoice` and `TabChoice` its `Tabs`, `ChipChoice` its `RadioGroup`. Forms, buttons, inputs, toolbars, search lists, tabs, tooltips and audio sliders use `Primitives.tsx`, `FilterList.tsx` and `Choices.tsx`. The app and demo share CSS with [shared tokens and Base UI states](../guides/desktop-styles.md); what every layer shares (window drag strips standing down, close requests, Escape, a menu joining the layer of the field it is for) is in `layer.tsx`; only this folder imports Base UI (ESLint) |
| `src/renderer/views/` | Screens, mirroring kit's folders (`thread/`, `bots/`, `marketplace/`, `settings/`, `routines/`, `call/`, `screen/`); ⌘F find in the open chat is `FindBar.tsx` over `use-conversation-find.ts`, which searches what messages say in the transcript (`data-find-root`; only text under `data-find-text`, as on the phones and the terminal; `data-find-block` keeps a table cell's text to itself) and paints matches with CSS custom highlights (`lib/transcript-find.ts`), keeping the current match as messages load and scrolling it into view on both axes (`lib/find-position.ts`) |
| `src/package.json` | `{"type": "module"}`: Node's test runner (`npm test`, `--experimental-strip-types`) loads `src/` as ES modules instead of reparsing each file with a `MODULE_TYPELESS_PACKAGE_JSON` warning. The app's own `package.json` stays without `type`: electron-vite picks the main and preload output format from it, and the Playwright specs in `e2e/` use `__dirname`. So `e2e/fixture-command.test.ts` still prints that warning once per `npm test` |
| `native/speech-macos/` | `codync-speech`, a Swift helper that hears dictation and on-device calls with Apple's recognizers ([on-device speech](../features/on-device-speech.md)) |
| `tools/export-symbols.swift` | Renders the SF Symbols the app uses into masks at build time (macOS) |

The renderer owns all state; closing the window hides it, so the menu bar keeps its data. A Mac can [hide that icon](desktop-app/menu-bar-icon.md) too.
HTTP to the host leaves from the main process (the loopback API has no CORS).

Every 5 s the main process checks its host (`src/shared/host-setup.ts`, used by `host-controller.ts`): something
answers on the port, it is a Codync host of this environment, its token reads, and (not against a `CODYNC_PORT` dev
host) it runs this app's own host binary, same contents and path. Another build is replaced right away with
`codync-host install`, which stops the old service and waits for it to exit first, once per build (again once the
app's host has answered in between): one still answering after that isn't a service the app can stop, and the window
names its path. The app reads its own host binary's hash again before replacing, keeping the last good one, and retries
an unreadable one on every check, so a passing lock (an update, antivirus) doesn't leave it stuck. Six failed checks in a row show the failure
with Try again, and report it as `host_setup_failed` with the check that failed as its `reason`
([analytics events](../reference/analytics-events.md)). The host's port answers from the moment the host binds it
(`host/src/api/startup.rs`): until its API is ready (store, bots, network) the app's `/health?app=true` gets `503` and
`{"starting": true, …}` (others hear a success earlier [while a large database is upgraded](../guides/updates/standalone-hosts.md#a-large-database)), while every other request waits for the API, so a call made across a restart (an agent's, an
app's) is answered late, never refused. It waits as long as its caller does (20 s for most of the desktop app's calls);
one given up on before the API is ready is dropped, never made. The app reads `starting` as a host still starting, not
one that doesn't answer: the window stays on "Starting the host…", such checks don't count toward the six, and no
reinstall is tried; only five minutes of them in a row (`STARTING_LIMIT_MS`) show a failure, reported with `reason`
`starting`.

Unsent composer text is kept per computer, separately for every bot, and saved to
`localStorage`, so switching conversations or restarting the app restores the exact text; the draft's attached files
are kept in IndexedDB the same way ([draft lifetime](../guides/composer.md#draft-lifetime)). Submitting clears only that conversation's draft. Drafts are
cleared when the host identity changes or the bot is deleted. iOS and the TUI keep drafts the
same way; the shared desktop behavior covers macOS and Linux.

The desktop mirror cache is bounded in `localStorage`; see [mirror cache](desktop-app/mirror-cache.md).

When several computers are selected, the sidebar groups bots by computer, with connection
status and update notices in each section. Drag a heading or press Alt+Up/Down on the
heading to reorder sections: as on the iPhone, a dragged heading lifts (a copy follows the
pointer), every section folds into its heading, the others make room as it passes them, and
they unfold on release (`BotRoster.tsx`). Click a heading to fold its bots.
Order and folded sections stay on this device; the iPhone and other computers keep
independent orders even when signed in to the same account. Filtering a computer out
does not discard its position. One selected computer gets no heading. Inside each computer,
pinned rows come first, then foldable section headers in device-local order, initially sorted by name (name,
bot count, and while folded the highest [notification dot](../design/notification-dots.md) of what's inside, no count; folded state saved on this device), then rows in no
section (under a "Bots" label when there are sections). A row's right-click menu has Move to
section, a section header's has Rename section and Remove section (all of them once
the host answered); a move or rename the host refuses is put back. Bots stay among their
computer's bots (pinned bots move among all pinned bots, an unpinned bot
also stays inside its section); drag a bot row or press Alt+Up/Down on the selected bot to reorder
it ([bot order](../features/computer-order.md#bot-order), synced through the host), and
Up/Down navigation skips folded computers and sections.
Search still includes their bots. Ordering is saved locally immediately and survives restart, with separate
preferences per account and cloud environment. See [computer ordering](../features/computer-order.md).
The TUI connects to one host at a time, so it keeps its single roster.

## Platform notes

- **First-run computer access** uses a capsule with one permission per panel, the app icon above it, and directional transitions (disabled with Reduce Motion). GitHub Star is the optional final panel and shares its answer history with the invitation at the fifth prompt. macOS has three permission panels; Linux combines capture and input; Windows only shows control availability. The page shown survives the app quitting and reopening (macOS's Quit & Reopen after a grant), moving past it once its permission is granted. Settings and the menu-bar setup keep their permission overview. iOS, Android and the terminal UI continue to show remote permission status and direct people to this desktop setup; they cannot request these desktop OS grants.

- **Ko-fi invitation** (`views/KofiPrompt.tsx` on the `InviteSheet` the star ask shares, `lib/use-kofi-ask.ts`, rule in `lib/kofi-ask.ts`): a sheet at most three times per computer, at 3, 30 and 90 active days (days it sent a prompt on, voice calls and task threads included; counted from 2.49.2). Each one comes at the next opening of the chat window once its count is reached (the launch, or showing it again after it closed to the background; not coming back from behind another window), never in the one that reached it, and waits the days between its mark and the one before, counted from the last, so one that came late never brings the next one sooner. It counts once on screen, answered or not; *Support on Ko-fi* ends them, *Not now* (or Escape, or a click outside) leaves the next one waiting. An opening with a GitHub star ask due or What's new up leaves it for a later one, so one invitation comes at a time. The days follow KDE's yearly ask and the stores' three-a-year rating rule: after people have found value, then rarely. The terminal UI shows the same sheet at start, after What's new (`host/src/tui/app/kofi.rs`, state in `tui-kofi-invite`, days it sent a message on); esc closes it and its link opens in the terminal. Each client keeps its own state, like the star ask: it's a client's invitation, not host state. iOS and Android don't show it: App Store and Google Play rules on external tip links outside the US.
- **Local host recovery** uses the Codync character: looking around and bobbing while starting,
  resting for setup, and a still sad expression, open eyes whose outer corners droop and no mouth, if the host is missing or
  failed. Error text and install/retry actions remain available in both full-window and compact
  recovery layouts. Reduced motion removes the animation. This screen belongs to the desktop
  service manager; iOS, Android and the TUI connect to hosts but do not install or start that service.

- **SSH startup** in the shared desktop UI keeps the workspace open whenever saved profiles
  exist. With no online computer, the detail pane shows each profile's connection
  progress, failures, reconnect and host-key confirmation controls, plus local host
  install/retry actions. Manage computers stays reachable throughout. The computer
  filter distinguishes connecting, attention, disconnected and opening states (an SSH
  computer that connected before is listed with the other computers as Offline while it
  reconnects, not as a pending profile; an Offline heading on any client has
  Reconnect, `arrow.clockwise`, that tries at once with a spinner while it runs) and
  keeps local recovery actions reachable when a remote computer is already online.
  iOS uses direct/encrypted host connections, and the TUI connects to one host;
  neither manages desktop SSH profiles. Windows uses the native OpenSSH Client
  in `%SystemRoot%\System32\OpenSSH` and checks the listener's owning process
  through `Get-NetTCPConnection` before sending the host token. Install OpenSSH
  Client in Windows Optional features if it is missing. Keys stay in the local
  SSH agent or selected key file, including a public key that selects a 1Password
  agent identity. Windows drive and UNC key paths are supported. Disconnect and
  quit close the tunnel; startup, with an SSH computer saved, removes leftover tunnels for this app variant.
- **Icons**: SF Symbols may only ship in apps for Apple platforms, so the masks are generated
  on macOS at build time and never committed; Linux draws the closest Lucide icons.
- **On-device speech** is macOS only; Linux calls use OpenAI or Gemini on the user's key.
- **Host**: the Mac app bundles `codync-host` in `Contents/Resources`; Linux uses the installed
  host (an AppImage's mount path changes on every launch, so a service can't point into it).
- **Linux launcher**: `install.sh --app` writes `codync.desktop` (`Icon=codync`, the hicolor icons
  copied out of the AppImage with `--appimage-extract`, which needs no FUSE) and deletes the
  `com.pokai.Codync.desktop` older installs wrote. GNOME ties the window to the entry named after
  its Wayland app ID, which Electron takes from the app's name since `package.json` has no
  `desktopName`; another name shows Codync twice in the Dock (`tools/install-sh-test.mjs` checks both).
- **Windows** (x64 or ARM64, per-user NSIS install; the installer is signed through SignPath once the Foundation's release certificate is issued, until then SmartScreen warns once: [Windows signing](../guides/development/releases.md#windows-signing)) bundles
  `codync-host.exe` and `codync-hostw.exe` in `resources/`. `codync-host install` writes the
  per-user Run key (`HKCU\…\Run\CodyncHost`), which starts `codync-hostw.exe` at sign-in: a
  windowless launcher that runs the host with a hidden console (the agents share it, so none
  opens a window) and restarts it when it exits. One launcher runs per data folder (a second one,
  say from the Run key and the app at once, exits). App updates stop the host first, as on macOS.
  Agents start through `cmd /c` (`host/crates/agent/src/shell.rs`), setup terminals use ConPTY
  (`portable-pty`), and the vault key lives in Credential Manager. Not on Windows yet: Remote
  screen (no screen helper; bots' [computer use](../features/computer-use.md) works), on-device speech, the Claude Code status
  line hook (usage still comes from `claude -p /usage`, ACP and each agent's own report), and `curl | bash` installers (npm installs and Claude Code's PowerShell installer
  work). The tray icon is the app icon; left-click opens the chat, right-click the menu.
- **Remote screen** on macOS registers `CodyncScreen.app` (built from the Xcode `Screen` target)
  as an SMAppService agent; Linux starts its helper from the host, as before.
- **Other computers in the account** are reached through this computer's own host and SSH
  tunnels, except the account's Codync Cloud computers: the main process opens the relay's encrypted channel to each
  (`main/channel/`, the iPhone's `ChannelTransport` over the relay only, since a cloud computer has no address to
  dial), asks each for access once per launch (they approve the account's devices by themselves), and the window uses them
  like any computer: chats, bots and their settings, setup terminals. The channel is open only while someone looks
  at the window (shown, not minimized, the computer used in the last 10 minutes: `main/attention.ts`), as a phone
  connects only in the foreground, since a connected device keeps a cloud computer awake and billed. The channel
  pings every 15 s and, at the next ping, gives up on a socket silent for over 35 s (the relay answers pings without waking its Durable
  Object, so they cost a cloud computer nothing); when the computer wakes from sleep (`powerMonitor` `resume`,
  `onWake` in `attention.ts`) it drops the socket at once, since one from before the sleep may be half-open, and
  dials again without waiting out its backoff if anything is waiting (`relay_socket_dropped`, #1459). Other
  computers' "Ask for access" rows show status only: the product targets one computer. Every offline row
  but a cloud computer's (deleted in its own section) has *Remove from account* (confirmed first); an older copy of a computer the app uses also reads
  *Older copy · last seen …*.
- **Updates**: electron-updater reads the release GitHub marks latest, and only the release gate
  (`tools/release-gate.py`) sets that mark
  ([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)).
  On macOS the app removes an idle installer job (`<appId>.ShipIt`) whose update request is gone:
  launchd would otherwise restart it every 2 seconds, forever.

## Development

SSH host discovery preserves the remote login shell's `PATH`, then searches
`/opt/homebrew/bin`, `/usr/local/bin`, `/home/linuxbrew/.linuxbrew/bin`,
`~/.local/bin`, and `/Applications/Codync.app/Contents/Resources` (Electron) or
`Contents/MacOS` (older native apps). Custom prefixes or relocated app bundles
must expose `codync-host` through the remote login shell's `PATH`.
Managed tunnels use `ssh -S none` to bypass connection sharing: the app's SSH
child must own the listening socket and stay alive until disconnect. This keeps
`ControlMaster` / `ControlPersist` in the user's config from transferring the
forward to a shared master that outlives the app.

For a read-only integration check against an already trusted SSH computer,
run `node --experimental-strip-types tools/ssh-e2e.mjs <ssh-alias>` from
`apps/desktop`. It checks discovery, listener ownership, host identity, API
authentication, bot sync and history, SSE, disconnect/reconnect, and an occupied local port.
It uses port 19222 on the remote computer and leaves bots and settings unchanged.
An explicit user and identity file can follow the alias; Windows uses its native
OpenSSH Client and listener ownership check, just like the app.

```sh
cd apps/desktop
npm ci
npm run icons                       # macOS: SF Symbol masks
npm run dev                         # main checkout: Codync Dev, separate host on 19223
                                    # linked worktree: a sandbox beside it (docs/guides/dev-app.md)
CODYNC_PORT=19333 CODYNC_HOME=/path/to/home npm run dev   # against a manually run host
npm run typecheck && npm run lint && npm test
```

UI checks: `CODYNC_HEADLESS=1` keeps every window off the screen (what `npm run dev -- --cdp` sets:
[headless by default](../guides/test-stack/e2e-checks.md#headless-by-default)), `CODYNC_SHOW_INACTIVE=1` opens the window without taking focus,
`CODYNC_DEBUG_OPEN=newBot|newGroup|plugins|computers|<bot name>` opens a screen, and
`CODYNC_REMOTE_DEBUG=<port>` lets a script drive the renderer over the DevTools protocol.
Each packaging script names its environment:

```sh
npm run dist:mac:dev      # dev cloud, Clerk development
npm run dist:mac:main     # main: what the release workflow ships
npm run dist:linux:dev    # / dist:linux:main
npm run dist:win:dev      # / dist:win:main, on Windows (builds the bundled host with rustup)
```

They write `resources/account-config.json` for that environment, and the Mac ones build the
bundled host (`tools/native-host.mjs`, universal, through rustup's pinned toolchain) for the same
one, so app and host always match, plus the Codync Screen helper (`tools/native-screen.mjs`) and
the on-device speech helper `codync-speech` (`tools/native-speech.mjs`, universal in both environments:
it builds in seconds). Packaging stops if the bundled host or the speech helper is missing (`tools/verify-build.cjs`).
`dist:mac:dev` builds only what this Mac runs: the app folder for its architecture
(`dist/mac-arm64/Codync Dev.app` on Apple silicon), the host for that architecture in the faster
`dev-app` profile, and signatures without Apple's timestamp server (only notarized builds need it;
asking it for every file adds about 5 minutes). `CODYNC_HOST_PROFILE` (`dev-app` or `release`)
overrides the host's profile: the release workflow's Windows dry runs on PRs into `dev` build
`dev-app`, since nothing they make ships (its macOS job runs only on tags, manual runs and release PRs into `main`, all on `release`).
`CODYNC_SCREEN_BUILT=1` leaves the Codync Screen step out of `dist:mac:dev`: `tools/install-dev.sh` sets it, having
built the helper itself first ([why](../guides/xcode-build-cache.md#how-it-works)). Packaging doesn't check for that
helper, so setting it by hand can package an older one or none.
Extra electron-builder flags go after `--`.
`dist:mac:dev` signs with the team 7FUM8A8H72 development certificate (`CSC_NAME` in
`package.json`): the Screen launch agent only runs code from that team, and the keychain holds
another team's certificate electron-builder would otherwise pick. When it is renewed, update the
name there and in `signDevHost` (`tools/native-host.mjs`), which otherwise falls back to an ad hoc
signature and Keychain asks after every rebuild again.
Codync and Codync Dev can run side by side: separate app identities, host services, ports, data and login callbacks. See [Dev app isolation](../guides/dev-app.md) for the resource map and external signing/account setup.

For a local signed Mac build, explicitly select a development identity from the project's
team with `-c.mac.identity="Apple Development: …"`; use `--dir --arm64` and
`-c.mac.notarize=false` only for local development. Automatic identity discovery can select
an old certificate from another team. `security find-identity` alone does not establish that
a certificate is still trusted: verify its exported public certificate with
`security verify-cert -c certificate.pem -p codeSign -R ocsp -R require` before signing.
If Gatekeeper reports `CSSMERR_TP_CERT_REVOKED`, fix the signing identity rather than
disabling security checks. Distributed builds still require Developer ID signing and notarization.

## Composer checks

Composer keyboard behavior, animation and durable draft storage, with a host-free
regression fixture: [composer checks](../guides/composer.md).

Section headings and the unsectioned Bots group also drag up or down within their computer. Alt+Up/Down on a focused heading moves it one place. Dragging folds the groups temporarily; cancelling restores the order, and dropping saves it per computer on this device.

Roster action submenus open beside their parent on hover, click, Enter or Right. They flip left near the window edge; a short hover delay keeps the path into the child stable. Left or Escape returns to the parent. This mouse-specific behavior is desktop-only: iPhone uses its native context menu, Android keeps touch submenus, and the terminal uses keyboard prompts.
