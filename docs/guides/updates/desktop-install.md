---
description: Read before you change how the desktop app installs its own update, or when an update is refused, stays on Restarting… or leaves the old version in place.
---

# Installing the desktop app's update

How `apps/desktop/src/main/updates.ts` gets from a finished download to the new version (macOS's installer job is in
`ship-it.ts` beside it). How it finds and downloads one, and when it may install by itself:
[the desktop app](../updates.md#desktop-app).

The version being replaced does it, and is the one that notices when the release isn't in place. So a change here takes
effect from the update after the one that brings it: an update from 2.67.0 or older still goes as *Until 2.68.0* says
below, and says nothing when the release isn't in place afterwards.

## Contents

- [Ready to install](#ready-to-install)
- [Stopping the host](#stopping-the-host)
- [While macOS's installer works](#while-macoss-installer-works)
- [When the release isn't in place](#when-the-release-isnt-in-place)
- [Tests](#tests)

## Ready to install

On Windows and Linux a finished download is ready. On macOS it isn't yet: electron-updater hands the archive to
Electron's own updater (Squirrel.Mac, `macInstaller` in the code), which unpacks it and checks its signature, for 5 to
20 seconds in the runs measured, and can refuse it. Only that updater's `update-downloaded` makes the release ready
(`staged`, **Restart to update**); until then the button reads **Downloading… 100%**. Until 2.68.0 electron-updater's
own event counted on macOS too: a restart asked for in those seconds stopped the host and then waited, and for a
release macOS refused it waited for good, on **Restarting…**, with no phone reaching the computer.

Once it is ready, macOS installs it whenever the app quits, however it quits: its installer (ShipIt) already waits for
that. So a release that must not install on the way out is never downloaded. A signal (`kill`) then ends the app
without its `before-quit`: macOS installs the release all the same, but the host keeps running and no install is
recorded, so one that fails goes unsaid. Quitting while macOS still unpacks installs nothing and counts as no failure:
the next start says nothing, and the next check finds the release again.

## Stopping the host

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

## While macOS's installer works

For the seconds macOS's installer (ShipIt) takes to swap the bundle, no Codync window shows.
Opening the old app then would cancel the install ("App Still Running"), so the app records
the install it starts, on Restart or on Quit with a staged release (`updateInstalling`),
and an older copy launched within two minutes, while ShipIt still runs, quits at once. A detached wait opens Codync again once ShipIt stops
(at most two minutes): the new release comes forward after an install, and the old one opens
normally after a failed attempt instead of staying shut.

## When the release isn't in place

The app can open again on its old version. ShipIt gives up after three tries, and a restart then opens the app that is
there. A shutdown or a logout can stop ShipIt halfway: launchd gives its job 5 seconds to end, and an install took 5 to
15 in the runs measured. So the record of an install (`updateInstalling`) holds the release, the version that asked for
it, when, and whether the app was quitting anyway (`onQuit`). The next start that finds that same version running knows
that the release isn't in place (`Updates.afterInstall`); a newer version someone installed by hand is no failure. On
Windows and Linux nothing tells whether the installer still runs, so there an old copy opened within two minutes waits
two minutes more before it says so, or leaves it to its next start when it closes sooner. Meanwhile it doesn't check for
a release by itself, and if someone tries again during the wait, it tells how that goes instead: the install before it is
then only reported. Then:

- **It is reported**: `app_update_failed` with the stage `swap` and a category of why, from the end of ShipIt's log
  (`~/Library/Caches/<app id>.ShipIt/ShipIt_stderr.log`, `installerFailure`). It goes by each error's domain and
  code, since the words are in the Mac's language. `not_run`: ShipIt wrote nothing since it was asked; `interrupted`: it
  began and wrote no end, so it was stopped. A log that can't be read makes it `other`: the reason never keeps the app
  from starting. On Windows and Linux there is no such log, so it is always `other`.
- **It is said and offered again**: the Update badge is there at once, and its tooltip, **Settings → Updates** and the
  menu bar's Updates menu say that the update didn't install. Only someone who chose the update (**Restart to update**
  or the badge, kept over the restart in `updateRelaunchInFront`) gets a dialog too, `UpdateNotInstalled`, with
  **Try again**. All of this stays while the app checks by itself, also when that check fails, until one finds another
  release, none, or this one when it may install by itself (the next point).
- **It isn't installed by itself again**, also after another start (`updateFailed`), or the app would close every day
  for nothing. It isn't even downloaded, since macOS installs what it has on the next Quit. **Update**, **Check for
  updates** and another device's request try it again; after **Check for updates** it still waits for **Restart to
  update** or a Quit. A newer release installs by itself as always. So does this one when its install was only stopped
  on the way out (`onlyStopped`), which says nothing against the release: the app was quitting anyway, and ShipIt was
  cut off (`interrupted`), never ran (`not_run`) or found Codync open again (`app_running`). Only ShipIt's log tells
  that, so on Windows and Linux a release that isn't in place always waits.

A release macOS refuses before the app closes is told the same way, with the stage `unpack`, and so is an installer's
error while the app is still open, with `install`. The dialog then also comes up for someone who pressed only **Check
for updates**, since that press downloaded the release. The one reason a person can mend is where the app runs from:
opened from the disk image, or from Downloads, where macOS runs a copy of it, it is on a read-only volume and can't be
replaced, so the text says to move Codync to Applications, and the dialog has only **OK**. Nothing closed for a refused
release, so it isn't remembered, and the next daily check tries it again.

What the app says is its own (`problemText` in `apps/desktop/src/shared/update-action.ts`), never the installer's
words, which are in English or in the Mac's language whatever Codync's is. Other failures still show the error as it
came, in **Settings → Updates** and the menu bar's Updates menu alone: a check or a download that someone asked for
(one nobody asked for is only reported), and a host that can't be stopped, after *Update paused:*. The Update badge's
tooltip then says only what a press does (`updateTip`).

`UpdateState.error` holds which of these it is, and for a release that didn't install whether the person chose it
(`UpdateProblem`). The tooltip, the dialog and its buttons go by that, never by the sentence.

## Tests

Run `cd apps/desktop && npm run typecheck && npm run lint && npm test`. The updater tests load the
actual main-process modules with fake Electron, service commands, network and
timers; they never stop a real host or replace an installed app. Coverage includes
manual and idle installation, renderer state broadcasts, download errors, repeated
clicks, errors during shutdown, staged Quit, host restart markers, binary health
checks and development-build exclusion. The native quit event ordering has a
separate regression test and an updater integration test. The `latest.yml` merged for
both Windows architectures is read back with electron-updater's own parser
(`windows-update-feed.test.ts`), so an upgrade of electron-updater or of its js-yaml that
can't read it fails there.

A sandbox has no updater, so a change to this page's subject is walked in the packaged Dev app, on a disposable
cloud Mac from a temporary branch's workflow, never where Codync Dev is installed: the walked app has its identity.
Take the previous published build, put the branch's own build into its `app.asar` and that archive's new header hash
into `ElectronAsarIntegrity`, and sign it ad hoc with the published app's own requirement
(`codesign --force --sign - --preserve-metadata=entitlements -r="designated => …"`, read with `codesign -d -r-`).
macOS's installer holds the release against that requirement, so this takes no Apple key and only a really signed
release installs. Then let it update from the public Dev feed: opened from a read-only disk image, macOS refuses the
release; in a folder that can't be written once it is ready, the swap fails. Quit it from its own menu: a signal skips
[what the app does on the way out](#ready-to-install). A shutdown is macOS's own quit request
(`NSRunningApplication.terminate`), then `launchctl bootout` of ShipIt's job as soon as it begins. A first start can take
longer than the 30 seconds after which the app checks by itself: save a fresh `updatesLastCheck` in its
`host-prefs.json` before it, or what the walk presses comes too late.

Walked that way on macOS (2027-01-01): a refused release, a failed swap and the retry that then installs it, **Update**
pressed while the release downloads, Codync's own Quit while macOS unpacks and with a release ready, a shutdown that
stops ShipIt, after which the release downloads by itself and goes in at the next Quit, and the menu bar's Updates menu
after both failures. Unverified: a real shutdown or logout, and on Windows and Linux any update that doesn't install;
only unit tests stand in for that.

The macOS and Windows bundled-host branches and Linux's externally managed host
branch run against simulated OS boundaries. These tests do not replace a signed
release upgrade on each OS. They cover the state the UI renders (checking, download
percentage, staged, restarting, errors) and the labels of the shared update action,
not the rendering itself. `tray.test.ts` reads what the menu bar's Updates menu says of each
failure in the menu that `tray.ts` builds. `e2e/update-not-installed.spec.ts` checks the
Update badge, the dialog and **Settings → Updates** in a sandbox's own window, which it tells
the states a sandbox never reaches (`showUpdate` in `e2e/app-model.ts`).

The release workflow publishes `latest-mac.yml`, `latest.yml` and `latest-linux*.yml`
after the app archives they point at. Installs read the release GitHub marks *latest*,
which only the release gate sets: once every feed is up and the App Store and Google Play have
phone apps the release serves
([holding releases](../../reference/compatibility.md#holding-releases-for-the-stores)).
`latest.yml` lists both Windows installers (x64 and ARM64), and electron-updater picks the
one matching the installed app; it is published only after both Windows builds succeed, so a
failed ARM64 build holds the whole release until it is re-run.
macOS build versions follow the marketing version; the iOS build counter is independent.
