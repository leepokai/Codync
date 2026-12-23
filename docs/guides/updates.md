# App and host updates

A client and a host on versions that can't work together say which one to update:
[Client and host compatibility](../reference/compatibility.md).

## Desktop app

Release builds update through electron-updater from GitHub releases
(`apps/desktop/src/main/updates.ts`). Open **Settings → Updates** in the menu bar
to check for a release, turn scheduled checks off, or turn off automatic downloads
and installation (both on by default). The chat window's Settings has the same **Check for updates**
action on its Updates page. Only packaged `main` builds update: `npm run dev` and builds made
with `tools/account-config.mjs dev` never replace themselves with a release.

A check the person starts downloads right away and shows **Downloading… N%** with a
progress bar. A finished download never quits the app by itself (except at another device's
request, below): the button becomes
**Restart to update**, and choosing it shows **Restarting…** while the host stops and the
installer takes over. The relaunched app comes to the front (macOS doesn't activate an app
the installer relaunches from the background, so a one-shot `updateRelaunchInFront`
preference asks for it). A check the person starts that finds nothing new opens a
**You're up to date** dialog in the chat window; scheduled checks stay silent.

While a release is available, an **Update** badge sits right of **Extensions** in the
chat window's sidebar (`UpdateBadge`). One click restarts into the release
(`updates.install()`): straight away when it is staged, otherwise once its download
finishes, without a second click. Codync stays usable while it downloads; the badge fills a
ring with the progress, then spins while the app restarts. The badge disappears once Codync
runs the latest version.

For the seconds macOS's installer (ShipIt) takes to swap the bundle, no Codync window shows.
Opening the old app then would cancel the install ("App Still Running"), so the app records
the install it starts, on Restart or on Quit with a staged release (`updateInstalling`),
and an older copy launched within two minutes, while ShipIt still runs, quits at once. A detached wait opens Codync again once ShipIt stops
(at most two minutes): the new release comes forward after an install, and the old one opens
normally after a failed attempt instead of staying shut.

The app checks daily.
Automatic installation waits until no Codync window is focused, there has been no
keyboard/mouse input for ten minutes, and the local host reports that a restart would
[cut nothing off](#what-an-update-waits-for).
When another device asks this computer to update (`installHostUpdate`, see
[standalone hosts](#standalone-hosts-on-linux-and-macos)), the app downloads the release
whatever the automatic-download setting and restarts into it in the background as soon as a
restart would cut nothing off, without the focus and input conditions, for as long as the request lasts
(ten minutes). A staged update also installs when quitting. Manual installation can interrupt work.
The release it finds is the one the release gate marked latest, so it always works with the
phone apps in the App Store and on Google Play
([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)).

### What an update waits for

A turn still running when the host stops goes on in the same agent process on macOS and Linux, and the new
host takes it over ([agents that outlive a host restart](../architecture/agent-shim.md)), so an update doesn't
wait for it. It waits only for what a restart would cut off, `Hub::cut_off` (`host/src/hub/cut_off.rs`): a setup in a
terminal (an install, a sign-in), and a turn, or a thread whose task waits between turns, that has no
[actor row](../architecture/agent-shim.md#the-actor-row-written-as-it-changes). There is no row:

- **on Windows**, where the agents stop with the host, and for an agent that runs without a shim elsewhere;
- **whatever the agent does**: for a plan thread's, for one whose bot's
  [network is limited](../features/codync-sandbox.md#a-bots-network), on Linux for one in
  [Codync's sandbox](../features/codync-sandbox.md), and on a cloud computer for one holding keeper grants;
- **as long as it runs**: a group's turn, a workflow step's, one in a conversation with a bot on another computer, an
  answer to another of the bot's threads, one the agent began by itself about work it left in the background, one the
  host began (a call's opening, the watchdog's look, a conversation's conclusions; a follow-up's does go on), one with
  a switch waiting for its end (another agent, model or folder), and a compaction, but not one
  [beside running work](../features/context-and-memory/compact-beside-work.md);
- **for a moment**: until a turn's prompt is out, while the agent takes in a message sent into it, and until it answers
  a stop.

A thread whose task waits between turns for the user (an answer, a sign-in, trust in a folder), for a usage limit to
reset or for the network has no row as a rule: its agent is let go with the turn (`release_spent`). A card left open
between turns in a bot's own chat holds nothing up.

The desktop app, the updater and `installHostUpdate` all go by it: the host's loopback `/health` reports it as
`busy`, and the updater waits up to a minute for such a moment to pass before it gives up (`install::settled`).
`Hub::busy`, whether anything runs at all, only keeps a cloud computer awake. Until 2.65.0 every update waited for
every bot, though the screen beside it said none would be interrupted
([#1317](https://github.com/leepokai/Codync/issues/1317)).

**Known limits**:

- The refusal says "is working" of a thread that only waits, too. For one that waits for a usage limit or the network an
  update needn't wait: the next host sends its turn again (`fallback::resend`).
- An update doesn't wait for what an agent left running in the background between turns. Where the agent stops with the
  host, that work stops, and the task of a thread that waits on it ends as cut off.
- The desktop app looks every 30 s and then stops the host without looking again, so a turn without a row that starts
  in between is cut off. The updater looks again right before it stops the host.

### Installing

Before replacement on macOS, Codync unregisters its screen helper and stops the host
(`codync-host stop`), which runs from inside the app; on Linux the installed host keeps
running. If stopping fails, installation pauses with a retry action, and an install that
fails afterwards starts the host again. A Quit with a staged release whose host can't stop
doesn't quit: the app keeps running, and closing a window sends it to the background again
(`quitCanceled`, `QuitLifecycle.cancelQuit`). A
persistent restart marker makes the next app launch reinstall the host service from
the new bundle; remote screen registration is restored when the host reports that
it is enabled.

The desktop window's close-to-background handler also listens to Electron's native
`before-quit-for-update` event. On macOS, `quitAndInstall()` closes windows before
`app.before-quit`, so waiting for the latter blocks installation after the host has
already stopped. This lifecycle fix is desktop-only; iOS uses the App Store, and the terminal client
uses the independent host updater without Electron windows.

Installation requests are single-flight while the host stops and the installer
starts. An updater error during shutdown cancels that pending installation and
restores the host after the stop finishes; an installer exception also restores
the host and leaves the staged release available to retry.

### Quit

On macOS and Windows the app's Quit (the tray or menu bar menu's **Quit Codync**, the app menu's, ⌘Q / Ctrl+Q)
stops all of Codync (`FullQuit`, `apps/desktop/src/main/full-quit.ts`): a system alert says, in plain words, that
bots stop, routines don't run and the phone can't reach the computer until Codync opens again, and that closing the
window keeps them going (`quit-prompt.ts`). Confirmed, the app runs `codync-host quit`, which stops the host and its
agents (the agent shims too) and removes the service (the launchd plist, the Windows Run value), so nothing starts at
login; then the app quits, installing a staged update on the way out as before. The next launch finds no service and
installs it again (`HostController.refresh`). Only a host the app runs as its service stops (`ownsService`): Linux's
installed host, a host started by hand and a development host are left alone, without the prompt. Closing the window,
logging out and shutting down are not a Quit: the host keeps running until then, and the next login starts it only
with Open at login (below). `app_quit` reports
the outcome (`quit`, sent before the host stops; `canceled`; `stop_failed`, after which the app still quits).

### At login

A host inside the app updates only through the app, and the app doesn't open at login by default, so a host that
started at login on its own ran old code for good. On macOS and Windows the host's service now starts at login only
when the app does: **Open at login** (Settings, and the menu bar or tray's Settings) decides both. At login the chat window loads hidden. On launch the app probes an installed service and runs install if nothing answers, including after a login with the setting off. The app runs
`codync-host login on|off` (`HostController.syncLoginStart`) at each launch, after each install and whenever the
switch changes; `host_login_start_failed {on}` reports a failure. The service stays installed either way, so a host
already running keeps running (and launchd or the runner still restarts it after a crash):

- macOS: `launchctl enable|disable gui/<uid>/<label>`, kept by launchd across restarts. launchd refuses to load a
  disabled job, so `start` and `install` enable it for the load and disable it again (`service::unix::bootstrap`).
- Windows: the Run entry's on/off under `HKCU\…\Explorer\StartupApproved\Run` (first byte 2 on, 3 off), the switch
  Task Manager's Startup apps shows; the Run value stays, so the app still finds the service.
- Linux is unchanged: the app doesn't run the host there, and `systemctl --user enable|disable` decides.

### Recovering from a failed update

If **Restart to update** appears to do nothing, first quit Codync completely (on macOS,
**Codync → Quit Codync**, not just the window's close button). A downloaded update
may finish installing when the old app exits. Reopen Codync if it does not relaunch,
then check the version in **Settings → Updates**.

If it still fails, uninstall and reinstall the application from the
[latest release](https://github.com/leepokai/Codync/releases/latest).
Replace the application while keeping its data and settings. **Do not use Reset
all data, delete `~/.codync` (or a custom `CODYNC_HOME`), remove Codync's application
support/settings folders, or use a cleanup utility.** Those are data resets, not
update repairs; deleting the host's keys also changes its identity and requires
devices to pair again.

For a Mac installed from the DMG or one-line installer:

1. Quit Codync. Before moving the old app, remove its background host service:

   ```sh
   /Applications/Codync.app/Contents/Resources/codync-host uninstall
   ```

   This removes the service and restores the wrapped Claude Code status line;
   it does not delete the host's database or keys. If the app is installed
   elsewhere, use that app's path.
2. Move only `/Applications/Codync.app` to the Trash. Download `codync-macos.dmg`
   from the latest release and drag the new Codync app into Applications.
3. Open the new app. It reinstalls the host service. If the host remains stopped,
   run the new bundled host explicitly:

   ```sh
   /Applications/Codync.app/Contents/Resources/codync-host install
   /Applications/Codync.app/Contents/Resources/codync-host status
   ```

For a Homebrew app installation, quit Codync and use
`brew reinstall --cask leepokai/codync/codync`, then open Codync. The cask removes
the old service before replacement. Do **not** add `--zap`, which removes data.

On Windows, quit Codync and stop its bundled `codync-host.exe` with the `stop`
command before reinstalling the desktop app. On Linux, replace the AppImage or
reinstall the desktop package using the original installation method. For a
standalone host, run `codync-host stop`, reinstall using the original installer
or `brew reinstall leepokai/codync/codync-host`, then run `codync-host install`.
`codync-host uninstall` removes the background service, not the executable or
saved bots, so it is not a complete application uninstall.

Reinstalling gets the latest release, which can be older than what is installed while a
newer release waits for a store's review (App Store or Google Play)
([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)); then
download the installed version from its release page instead.

After reinstalling, confirm the app version and that the computer reconnects.
Existing bots and pairings should remain when the original data and keys are
kept. Repair the app on the affected computer: an SSH-connected Mac mini must
be reinstalled on the Mac mini, not on the computer displaying its SSH entry.

### Desktop updater regression tests

Run `cd apps/desktop && npm run typecheck && npm run lint && npm test`. The updater tests load the
actual main-process modules with fake Electron, service commands, network and
timers; they never stop a real host or replace an installed app. Coverage includes
manual and idle installation, renderer state broadcasts, download errors, repeated
clicks, errors during shutdown, staged Quit, host restart markers, binary health
checks and development-build exclusion. The native quit event ordering has a
separate regression test and an updater integration test.

The macOS and Windows bundled-host branches and Linux's externally managed host
branch run against simulated OS boundaries. These tests do not replace a signed
release upgrade on each OS. They cover the state the UI renders (checking, download
percentage, staged, restarting, errors) and the labels of the shared update action,
not the rendering itself.

The release workflow publishes `latest-mac.yml`, `latest.yml` and `latest-linux*.yml`
after the app archives they point at. Installs read the release GitHub marks *latest*,
which only the release gate sets: once every feed is up and the App Store and Google Play have
phone apps the release serves
([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)).
`latest.yml` lists both Windows installers (x64 and ARM64), and electron-updater picks the
one matching the installed app; it is published only after both Windows builds succeed, so a
failed ARM64 build holds the whole release until it is re-run.
macOS build versions follow the marketing version; the iOS build counter is independent.

## Standalone hosts on Linux and macOS

```sh
codync-host update --check
codync-host update
codync-host update --status --json
codync-host update --auto on
codync-host update --auto off
```

Use `--port` for a host on a nondefault port. `--force` explicitly allows a manual
update to interrupt bots. Stop a manually launched host before replacing it.
Automatic updates are on by default (`--auto off` turns them off) for a release
binary that the installed background service runs; Homebrew and app-bundled hosts
update through their owners. They check daily, when an update would
[cut nothing off](#what-an-update-waits-for); failures are reported in update status.

The TUI's action
list (`^k`) has **Check for updates**, which reports the result in the status line.
The API operations `hostUpdateStatus`, `checkHostUpdate` and `setHostAutomaticUpdates`
require a local connection, including an SSH tunnel.

`installHostUpdate` is also open to paired devices: it's what a client's **Update now**
calls when a computer is too old for it, and what **Update** on the computer's Codync row
calls: in the phones' Computer management, and on the desktop's Computers page for SSH
computers (and this computer on Linux; on macOS and Windows this computer's Codync is the app,
on its Updates page). That row compares `hello.version` with `hello.latestVersion`, the latest
release `update::release_watch` looks up at start and every 6 hours (a failed lookup is tried
again after 1, 5, 25, then every 30 minutes), and `checkHostUpdate` records too. It's null on
development builds, until a lookup succeeds, on Windows (no host update manifests), and on a
Homebrew host, which `brew` updates; then the row shows only the version. Otherwise it says
*Up to date* or *Version 2.29.0 is available.*, and next to **Update** also *Bots and threads won't be
interrupted.* when `hello.keepsWork` is true: its bots' agents run under shims, so a turn running when the
host restarts goes on, and an idle agent keeps what it runs in the background ([agent shim](../architecture/agent-shim.md); macOS and Linux from 2.56.0). The
desktop's own Updates page (this computer's `hello`) and the TUI's check say the same. `hello.canUpdate` says whether it can work there:
a release host the installed service runs, or one the desktop app bundles while that app is
open (it polls `/health?app=true` every 5 seconds; `canUpdate` needs a poll in the last 15).
Both cases are decided in one place, `update::route`. A standalone host schedules the
updater above. An app-bundled host can't replace itself, so it records the request and
reports it as `updateRequested` (when, in ms) in its loopback `/health` for ten minutes; the
desktop app downloads its release and restarts into it in the background once a restart would cut
nothing off (`apps/desktop/src/main/updates.ts`). While one would, the host refuses unless the call passes
`force`, and says what is in the way: the bot, or the thread by its title. The TUI keeps **Check for updates** only: it runs on the computer
or reaches it through `ssh -L`, so `codync-host update` there is the direct fix.

Installed services schedule the updater as an independent launchd job or systemd
user unit, so stopping the daemon does not kill its updater. The CLI returns after
scheduling; inspect progress with `--status`. A lock prevents concurrent updates.
The updater verifies the manifest's Ed25519 signature, platform, stable version,
URL, archive size and SHA-256 before extracting only the host executable.

It stages beside the installed executable, keeps a rollback copy, stops the old
service, atomically replaces the binary and starts the service with its existing
configuration. Health must report the expected version, binary fingerprint and
computer identity within 30 seconds. Startup failure restores and restarts the
previous binary. Data is preserved; this is binary rollback, not database rollback
or recovery from power loss during installation.

The host bundled in the Mac desktop app is updated with the app. Homebrew hosts use
`brew upgrade leepokai/codync/codync-host`, followed by `codync-host install`.
Development builds must be rebuilt. The independent updater refuses to overwrite
those installations. The Linux desktop app uses the installed host, which updates
with the commands above, independently of the app.

## Update telemetry

What the updaters run into goes to PostHog as categories, never messages
([analytics events](../reference/analytics-events.md)): `host_started` says how the host was installed
(`install`) and whether it updates itself (`auto_update`); `host_update_finished` how a standalone host's update
ended, what started it and the stage a failure stopped at (`update::Stage`, an `anyhow` context on each step's
error). Pending results survive later checks and retries in `update-state.json` until the running host
queues them for analytics. Cloud computers follow cloud orders and report `auto_update: false`.
`app_update_failed` records where the desktop app's
own update failed and a category of why (`apps/desktop/src/shared/update-failure.ts`). A host the desktop app
bundles updates only while the app runs: one whose app stays closed reports nothing about updates and keeps its
version.

## Release configuration

Both workflows (`host.yml`, `release-desktop.yml`) run for a `vMAJOR.MINOR.PATCH` tag and publish
without the *latest* mark (`host.yml` also publishes `dev` to the
[dev release channel](development.md#dev-release-channel)); `release-gate.yml` sets it and updates the Homebrew tap (secret
`TAP_TOKEN`). Keep the host Cargo version, `apps/desktop/package.json` and the marketing
version aligned before tagging; the desktop workflow fails when the app and host versions
differ. The host workflow refuses a tag/version mismatch. Existing clients without this
updater need one manual upgrade to adopt it.

The host manifest public key is committed as `packaging/updates/host-public-key.txt`;
replacing it breaks updates for installed hosts. The Actions secrets the release workflows
read: [secrets](../reference/secrets.md#github-actions-leepokaicodync).

The desktop workflow signs and notarizes the Mac app and builds its DMG and zip; it builds
the Linux AppImage, deb and tar.gz on x86_64 and arm64. The host workflow builds each
platform's archive without secrets; once all are built, its `release` job signs them
(`codync-host-<platform>.update.json` and `.update.json.sig`) and uploads them together. Signing fails if a private key does not match the committed public
key. Never commit private keys or put them in command-line arguments.

A published release must include these assets before clients can update. Feeds and
manifests are uploaded after the archives they point at. The desktop app treats a
release without its platform's feed as nothing to install yet (its build is still
uploading); a host reports a missing manifest as a check failure. No unsigned fallback is
used. Building locally or configuring secrets does not publish a release.

## References

- [electron-updater](https://www.electron.build/auto-update)
- [Grok Bot's safe relaunch gate](https://github.com/b-nnett/grok-bot-0.18-reconstructed/blob/main/source/electron-main/update/safe-relaunch-gate.ts)

Grok Bot supplied the reference for opt-in, staged updates and idle-gated restart.
Codync uses window focus and input idle time; it does not require a locked screen.
