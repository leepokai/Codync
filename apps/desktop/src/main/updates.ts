import { execFile, execFileSync, spawn } from 'node:child_process'
import { EventEmitter } from 'node:events'
import { closeSync, existsSync, fstatSync, openSync, readSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { app, autoUpdater as macInstaller, BrowserWindow, ipcMain, powerMonitor, shell } from 'electron'
import electronUpdater, { type UpdateInfo } from 'electron-updater'
import type { AnalyticsEvent } from '../shared/analytics'
import type { UpdateState } from '../shared/ipc'
import { installerFailure, MOVE_TO_APPLICATIONS, NOT_INSTALLED, updateFailure, type AppUpdateError, type AppUpdateStage } from '../shared/update-failure'
import { isMainEnvironment } from './account'
import { identity } from './environment'
import { prefs, type HostController } from './host-controller'
import { isMacBuild } from '../shared/mac-release'
import { MacDevProvider } from './mac-provider'

const { autoUpdater } = electronUpdater

/**
 * The app's own updates (electron-updater, GitHub for stable, signed R2 for distributed Dev, so a
 * local `dev` build never replaces itself with a release). Codync
 * coordinates its background services before the installer replaces the app: the host is
 * stopped first, and a restart marker makes the next launch reinstall it from the new bundle.
 */
const isMac = process.platform === 'darwin'
const macDev = app.isPackaged && isMac && identity.environment === 'dev' && isMacBuild(app.getVersion())
const enabled = app.isPackaged && (isMainEnvironment() || macDev)
const shipIt = `${identity.appId}.ShipIt`
const shipItFile = (name: string) => join(homedir(), 'Library/Caches', shipIt, name)

const bundlePath = () => join(app.getPath('exe'), '../../..')

/** How long another device's update request lasts: as long as that device shows it updating. */
const REQUEST_WAIT = 10 * 60_000
/** How long an install may take before an old copy that opens counts as its failure. */
const INSTALL_WAIT = 120_000

/** The install the app restarts or quits for: the release, the version that asked for it, and when. */
interface PendingInstall { version: string; from: string; at: number }

const pendingInstall = () => prefs.get('updateInstalling') as PendingInstall | undefined

/** Whether this is an old copy, opened so soon that the installer may still be at work. */
const openedMeanwhile = (install: PendingInstall) => install.from === app.getVersion() && Date.now() - install.at < INSTALL_WAIT

/**
 * macOS's installer (ShipIt) cancels when the old app runs again while it swaps the bundle
 * ("App Still Running"), and someone who sees no window for those seconds opens it. An old copy
 * launched during an install quits at once and opens the app again once the installer stops:
 * the new release after an install, this one after a failed attempt (`Updates.afterInstall`).
 */
export function yieldsToInstall(): boolean {
  const pending = pendingInstall()
  if (!pending || !openedMeanwhile(pending) || !shipItRunning()) return false
  reopenAfterInstall()
  return true
}

/** A detached wait (two minutes at most) for the installer job to stop, then `open`. */
function reopenAfterInstall() {
  const script = 'for _ in $(seq 120); do /bin/launchctl list "$0" 2>/dev/null | grep -q \'"PID" =\' || break; sleep 1; done; exec /usr/bin/open "$1"'
  spawn('/bin/sh', ['-c', script, shipIt, bundlePath()], { detached: true, stdio: 'ignore' }).unref()
}

export class Updates extends EventEmitter<{ change: []; upToDate: []; quitCanceled: []; setAutoCheck: [on: boolean]; setAutoDownload: [on: boolean] }> {
  state: UpdateState = {
    supported: enabled,
    checking: false,
    availableVersion: null,
    downloadPercent: null,
    staged: false,
    installing: false,
    notInstalled: false,
    autoCheck: prefs.get('updatesAutoCheck') !== false,
    // On unless turned off: installs still wait until Codync is idle and a restart interrupts no bot.
    autoDownload: prefs.get('updatesAutoDownload') !== false,
    lastCheck: (prefs.get('updatesLastCheck') as number | undefined) ?? null,
    error: null,
  }
  private userInitiated = false
  /** The person chose Update: restart into the release as soon as it's downloaded. */
  private installWhenDownloaded = false
  /**
   * Until when another device's request to update this computer (`installHostUpdate`) lasts: the
   * release downloads, and installs once that interrupts no bot, without waiting for the person.
   */
  private requestedUntil = 0
  /** macOS's installer is unpacking and checking the download. */
  private unpacking = false
  private lastError: unknown = null
  private preparing: Promise<boolean> | null = null
  private prepared = false
  private updateGeneration = 0

  constructor(private host: HostController, private track: (event: AnalyticsEvent) => void) {
    super()
  }

  register(windows: () => BrowserWindow[]) {
    ipcMain.handle('updates:state', () => this.state)
    ipcMain.on('updates:check', () => this.check())
    ipcMain.on('updates:install', () => this.installNow())
    ipcMain.on('updates:autoCheck', (_e, on: boolean) => this.setAutoCheck(on))
    ipcMain.on('updates:autoDownload', (_e, on: boolean) => this.setAutoDownload(on))
    this.on('setAutoCheck', (on: boolean) => this.setAutoCheck(on))
    this.on('setAutoDownload', (on: boolean) => this.setAutoDownload(on))
    this.on('change', () => {
      for (const w of windows()) w.webContents.send('updates:change', this.state)
    })
    removeStuckShipIt()
    if (!enabled) return
    const chosen = prefs.get('updateRelaunchInFront') === true
    this.afterInstall(chosen)
    // macOS relaunches the updated app from the background, behind the app in front, and ignores
    // `app.focus` there (cooperative activation); opening its own bundle brings it forward.
    if (chosen) {
      prefs.set('updateRelaunchInFront', false)
      if (isMac) void shell.openPath(bundlePath())
    }

    if (macDev) {
      autoUpdater.setFeedURL({ provider: 'custom', updateProvider: MacDevProvider })
      autoUpdater.allowDowngrade = false
      autoUpdater.disableDifferentialDownload = true
    } else this.host.on('updateRequested', () => this.installRequested())
    autoUpdater.autoDownload = false
    autoUpdater.autoInstallOnAppQuit = true
    autoUpdater.on('checking-for-update', () => this.set({ checking: true }))
    autoUpdater.on('update-not-available', () => this.upToDate())
    autoUpdater.on('update-available', (info) => this.available(info))
    autoUpdater.on('download-progress', ({ percent }) => {
      const rounded = Math.floor(percent)
      if (this.state.downloadPercent !== null && rounded !== this.state.downloadPercent) this.set({ downloadPercent: rounded })
    })
    autoUpdater.on('update-downloaded', (info) => {
      this.set({ availableVersion: info.version, downloadPercent: 100 })
      if (!isMac) return this.ready()
      // macOS's installer unpacks and checks it next, for seconds or longer, and can refuse it: a restart before
      // it is done would stop the host and wait for nothing.
      this.unpacking = true
    })
    if (isMac) macInstaller.on('update-downloaded', () => this.ready())
    // The latest release has no update feed for this platform until its build finishes
    // uploading: nothing to offer yet.
    autoUpdater.on('error', (error: Error & { code?: string }) =>
      error.code === 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND' ? this.upToDate() : this.failed(error))

    // A staged update installs on Quit, once the host has actually stopped; if it can't, the app keeps running.
    app.on('before-quit', (event) => {
      if (!this.state.staged || this.prepared) return
      event.preventDefault()
      void this.prepare().then((ready) => (ready ? app.quit() : this.emit('quitCanceled')))
    })

    setTimeout(() => this.scheduled(), 30_000)
    setInterval(() => {
      removeStuckShipIt()
      this.scheduled()
    }, 3600_000)
  }

  /** The first start after an install: the version that asked for it, open again, means the release isn't in place. */
  private afterInstall(chosen: boolean) {
    const pending = pendingInstall()
    if (!pending) return
    // Only macOS tells whether its installer still runs (`yieldsToInstall`); elsewhere this may be an old copy opened beside it.
    if (!isMac && openedMeanwhile(pending)) return
    prefs.set('updateInstalling', undefined)
    if (pending.from !== app.getVersion()) return
    const why = swapFailure(pending.at)
    this.track({ event: 'app_update_failed', stage: 'swap', error: why, manual: chosen })
    prefs.set('updateFailed', pending.version)
    this.set({ availableVersion: pending.version, error: whatToDo(why), notInstalled: chosen })
  }

  setAutoCheck(on: boolean) {
    prefs.set('updatesAutoCheck', on)
    this.set({ autoCheck: on })
  }

  setAutoDownload(on: boolean) {
    prefs.set('updatesAutoDownload', on)
    this.set({ autoDownload: on })
  }

  private set(change: Partial<UpdateState>) {
    this.state = { ...this.state, ...change }
    this.emit('change')
  }

  private checked(change: Partial<UpdateState>) {
    const now = Date.now()
    prefs.set('updatesLastCheck', now)
    this.set({ checking: false, lastCheck: now, ...change })
  }

  /** A check the person asked for answers even when there's nothing new (`upToDate`). */
  private upToDate() {
    this.installWhenDownloaded = false
    this.requestedUntil = 0
    const asked = this.userInitiated
    this.userInitiated = false
    this.checked({ availableVersion: null, error: null })
    if (asked) this.emit('upToDate')
  }

  /** Ready to install: the person restarts from the Updates page, or it installs once idle. */
  private ready() {
    this.unpacking = false
    this.set({ staged: true, downloadPercent: null })
    if (!this.installWhenDownloaded) return this.installWhenIdle()
    this.installWhenDownloaded = false
    void this.install(true)
  }

  private failed(error: unknown) {
    // What macOS's installer refuses comes twice: from the installer, and from the download that waited for it.
    if (error === this.lastError) return
    this.lastError = error
    this.updateGeneration++
    this.requestedUntil = 0
    prefs.set('updateRelaunchInFront', false)
    prefs.set('updateInstalling', undefined)
    // A preparation still stopping the host restores it after stop completes.
    if (this.prepared) {
      this.prepared = false
      this.host.resumeAfterCancelledUpdate()
    }
    const stage = this.failingStage()
    const asked = this.asked
    this.reportFailure(stage, error)
    if (stage === 'unpack' || stage === 'install') this.set({ error: whatToDo(updateFailure(error)), notInstalled: asked })
    else if (asked) this.set({ error: error instanceof Error ? error.message : String(error) })
    this.checked({ downloadPercent: null, installing: false })
    this.unpacking = false
    this.userInitiated = false
    this.installWhenDownloaded = false
  }

  private failingStage(): AppUpdateStage {
    if (this.state.staged) return 'install'
    if (this.unpacking) return 'unpack'
    return this.state.downloadPercent !== null ? 'download' : 'check'
  }

  private get asked() {
    return this.userInitiated || this.installWhenDownloaded
  }

  /** `app_update_failed`: a category only, never the error's message. */
  private reportFailure(stage: AppUpdateStage, error: unknown) {
    this.track({ event: 'app_update_failed', stage, error: updateFailure(error), manual: this.asked })
  }

  /** A minute of slack keeps the hourly timer from skipping a due check. */
  private scheduled() {
    if (!this.state.autoCheck || this.state.checking || this.state.staged) return
    if (this.state.lastCheck && Date.now() - this.state.lastCheck < (macDev ? 1 : 24) * 3600_000 - 60_000) return
    this.userInitiated = false
    reportedByEvent(autoUpdater.checkForUpdates())
  }

  /** Checks, downloads, or once a release is staged, restarts into it. */
  check() {
    if (!enabled) return
    if (this.state.staged) return void this.install(true)
    if (this.state.downloadPercent !== null) return
    this.userInitiated = true
    this.set({ error: null, notInstalled: false })
    reportedByEvent(autoUpdater.checkForUpdates())
  }

  /** The sidebar's Update badge: restarts into the available release, downloading it first. */
  installNow() {
    if (!enabled || !this.state.availableVersion) return
    if (this.state.staged) return void this.install(true)
    this.installWhenDownloaded = true
    this.check()
  }

  /** Another device asked this computer to update: download the release and restart into it in the background. */
  private installRequested() {
    this.requestedUntil = Date.now() + REQUEST_WAIT
    if (this.state.staged) return this.installWhenIdle()
    if (this.state.checking || this.state.downloadPercent !== null) return
    reportedByEvent(autoUpdater.checkForUpdates())
  }

  private get requested() {
    return Date.now() < this.requestedUntil
  }

  /**
   * Production follows GitHub latest. Distributed Dev follows its verified Mac feed.
   * A release that failed before waits until the person or another device asks for it, or the app would close for it
   * again and again. It isn't even downloaded: macOS installs what it has on the next Quit.
   */
  private available(info: UpdateInfo) {
    const wanted = this.userInitiated || this.requested
    const waits = !wanted && failedBefore(info.version)
    this.checked({ availableVersion: info.version, error: waits ? NOT_INSTALLED : null })
    if (waits || !(wanted || this.state.autoDownload)) return
    this.set({ downloadPercent: 0 })
    reportedByEvent(autoUpdater.downloadUpdate())
  }

  /**
   * Waits until a restart interrupts no bot and, unless another device asked for the update, the app is in
   * the background and nobody has typed for ten minutes. One that failed before waits for Restart to update.
   */
  private installWhenIdle() {
    const timer = setInterval(async () => {
      if (!this.state.staged) return clearInterval(timer)
      if (!this.requested && (!this.state.autoDownload || failedBefore(this.state.availableVersion) || BrowserWindow.getFocusedWindow() || powerMonitor.getSystemIdleTime() < 600)) return
      if (!(await this.host.isIdleForUpdate())) return
      clearInterval(timer)
      void this.install(false)
    }, 30_000)
  }

  private prepare(): Promise<boolean> {
    if (this.prepared) return Promise.resolve(true)
    const generation = this.updateGeneration
    this.preparing ??= (async () => {
      try {
        await this.host.prepareForUpdate()
        if (generation !== this.updateGeneration) {
          this.host.resumeAfterCancelledUpdate()
          return false
        }
        this.prepared = true
        // Both installer paths (Restart, and Quit with a staged update) pass here right before quitting.
        prefs.set('updateInstalling', { version: this.state.availableVersion, from: app.getVersion(), at: Date.now() })
        this.set({ error: null })
        return true
      } catch (error) {
        this.reportFailure('prepare', error)
        this.set({ error: `Update paused: ${error instanceof Error ? error.message : error}` })
        this.host.resumeAfterCancelledUpdate()
        return false
      } finally {
        this.preparing = null
      }
    })()
    return this.preparing
  }

  /** `inFront`: the person chose to restart, so the relaunched app comes forward. */
  private async install(inFront: boolean) {
    if (this.state.installing) return
    // Restart to update, or the Update badge's restart once downloaded: the person asked (`app_update_failed`'s `manual`).
    if (inFront) this.userInitiated = true
    this.set({ installing: true, notInstalled: false })
    try {
      if (!(await this.prepare())) return this.set({ installing: false })
      if (inFront) prefs.set('updateRelaunchInFront', true)
      autoUpdater.quitAndInstall(true, true)
    } catch (error) {
      this.failed(error)
    }
  }
}

/**
 * macOS's installer job (Squirrel's ShipIt) restarts every 2 s until it exits cleanly, so once its
 * update request is gone (a cleaned Caches folder) it fails forever and its log grows without
 * bound. An idle job without a request can't install anything: remove it.
 */
function removeStuckShipIt() {
  if (!isMac) return
  if (existsSync(shipItFile('ShipItState.plist'))) return
  execFile('/bin/launchctl', ['list', shipIt], (error, stdout) => {
    // Not submitted, or running right now (the next check finds it idle).
    if (error || stdout.includes('"PID" =')) return
    execFile('/bin/launchctl', ['remove', shipIt], () => {})
  })
}

/** What the person can do about a release that didn't install. Only a Mac runs an app from where it can't be replaced. */
const whatToDo = (why: AppUpdateError) => (isMac && why === 'read_only' ? MOVE_TO_APPLICATIONS : NOT_INSTALLED)

/** Whether the app closed for this release once and opened again without it (`Updates.afterInstall`). */
const failedBefore = (version: string | null) => version !== null && version === prefs.get('updateFailed')

/** Why the installer asked at `at` didn't put the release in place, by its own log. Only macOS's keeps one. */
function swapFailure(at: number): AppUpdateError {
  if (!isMac) return 'other'
  const file = shipItFile('ShipIt_stderr.log')
  if (!existsSync(file)) return 'not_run'
  // The end is enough: an installer that failed for a long time leaves a big one.
  const log = openSync(file, 'r')
  try {
    const { size } = fstatSync(log)
    const tail = Buffer.alloc(Math.min(size, 64 * 1024))
    readSync(log, tail, 0, tail.length, size - tail.length)
    return installerFailure(tail.toString('utf8'), at)
  } finally {
    closeSync(log)
  }
}

function shipItRunning() {
  if (!isMac) return false
  try {
    return execFileSync('/bin/launchctl', ['list', shipIt], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).includes('"PID" =')
  } catch {
    // Not submitted.
    return false
  }
}

/** autoUpdater reports a failed check or download through its 'error' event as well, handled in the constructor. */
function reportedByEvent(promise: Promise<unknown>) {
  // eslint-disable-next-line no-restricted-syntax -- the 'error' event already handles the failure
  void promise.catch(() => {})
}
