import { isMacBuild } from '../mac-release.ts'
import { EventEmitter } from 'node:events'
import path from 'node:path'
import type { AnalyticsEvent } from '../analytics.ts'
import type { UpdateState } from '../ipc.ts'
import * as updateFailure from '../update-failure.ts'
import { loadMainModule, settle } from './main-module.ts'

interface UpdatesInstance extends EventEmitter {
  state: UpdateState
  register(windows: () => unknown[]): void
  check(): void
  installNow(): void
  setAutoCheck(on: boolean): void
  setAutoDownload(on: boolean): void
}

/** `log`: what the installer's log holds, or the error opening it ends in; left out, there is none. */
type ShipIt = { request: boolean; job: 'none' | 'idle' | 'running'; log?: string | Error }

export function updaterFixture(options: { version?: string; packaged?: boolean; main?: boolean; platform?: 'darwin' | 'win32' | 'linux'; prefs?: Record<string, unknown>; shipIt?: ShipIt } = {}) {
  const platform = options.platform ?? 'darwin'
  const calls = { check: 0, download: 0, install: 0, prepare: 0, resume: 0, quit: 0 }
  // macOS's installer job: whether its update request exists, and its launchd state.
  const shipIt = { ...(options.shipIt ?? { request: true, job: 'idle' }), removed: 0 }
  const log = options.shipIt?.log
  const shipItLog = Buffer.from(typeof log === 'string' ? log : '')
  const list = () => {
    if (shipIt.job === 'none') throw new Error('Could not find service')
    return shipIt.job === 'running' ? '{\n\t"PID" = 42;\n};' : '{\n\t"LastExitStatus" = 256;\n};'
  }
  const launchctl = (_bin: string, args: string[], done: (error: Error | null, stdout: string) => void) => {
    if (args[0] === 'remove') {
      shipIt.removed++
      return done(null, '')
    }
    try { done(null, list()) } catch (error) { done(error as Error, '') }
  }
  const spawned: string[][] = []
  const opened: string[] = []
  const preferences = new Map(Object.entries(options.prefs ?? {}))
  const timers = new Map<number, { callback: () => unknown; ms: number }>()
  let nextTimer = 0
  let now = Date.UTC(2026, 9, 9)
  const behavior = {
    prepare: async () => {},
    check: async () => {},
    download: async () => {},
    install: () => {},
    focused: false,
    idleSeconds: 600,
    hostIdle: true,
  }
  const app = Object.assign(new EventEmitter(), {
    isPackaged: options.packaged ?? true,
    quit: () => { calls.quit++ },
    getPath: () => '/Applications/Codync.app/Contents/MacOS/Codync',
    getVersion: () => options.version ?? '2.11.2',
  })
  const handlers = new Map<string, (...args: unknown[]) => unknown>()
  const ipc = Object.assign(new EventEmitter(), {
    handle: (name: string, fn: (...args: unknown[]) => unknown) => handlers.set(name, fn),
  })
  const updater = Object.assign(new EventEmitter(), {
    setFeedURL: (feed: { provider: string }) => preferences.set('feed', feed.provider),
    autoDownload: true,
    autoInstallOnAppQuit: false,
    checkForUpdates: async () => { calls.check++; updater.emit('checking-for-update'); await behavior.check() },
    downloadUpdate: async () => { calls.download++; await behavior.download() },
    quitAndInstall: () => { calls.install++; behavior.install() },
  })
  // Electron's own updater: macOS's installer, which unpacks and checks what electron-updater downloaded.
  const macInstaller = new EventEmitter()
  const host = Object.assign(new EventEmitter(), {
    prepareForUpdate: async () => { calls.prepare++; await behavior.prepare() },
    resumeAfterCancelledUpdate: () => { calls.resume++ },
    isIdleForUpdate: async () => behavior.hostIdle,
  })
  const timer = (callback: () => unknown, ms: number) => {
    const id = ++nextTimer
    timers.set(id, { callback, ms })
    return id
  }
  // What the updater and its module for macOS's installer both reach.
  const system = {
    'node:child_process': {
      execFile: launchctl,
      execFileSync: list,
      spawn: (_bin: string, args: string[]) => { spawned.push([...args]); return { unref() {} } },
    },
    'node:fs': {
      existsSync: (file: string) => file === '/Users/me/Library/Caches/com.pokai.Codync.ShipIt/ShipItState.plist' ? shipIt.request
        : file === '/Users/me/Library/Caches/com.pokai.Codync.ShipIt/ShipIt_stderr.log' && shipIt.log !== undefined,
      openSync: () => {
        if (typeof log !== 'string') throw log ?? Object.assign(new Error('ENOENT: no such file or directory'), { code: 'ENOENT' })
        return 3
      },
      closeSync: () => {},
      fstatSync: () => ({ size: shipItLog.length }),
      readSync: (_fd: number, into: Buffer, offset: number, length: number, position: number) => shipItLog.copy(into, offset, position, position + length),
    },
    'node:os': { homedir: () => '/Users/me' },
    'node:path': path,
    './environment': { identity: { environment: options.main === false ? 'dev' : 'main', appId: 'com.pokai.Codync' } },
    '../shared/update-failure': updateFailure,
  }
  const globals = {
    Date: class extends Date { static override now() { return now } },
    Buffer,
    process: { platform },
    setTimeout: timer, setInterval: timer, clearInterval: (id: number) => timers.delete(id),
  }
  const { Updates, yieldsToInstall } = loadMainModule<{ Updates: new (host: unknown, track: (event: AnalyticsEvent) => void) => UpdatesInstance; yieldsToInstall: () => boolean }>('updates', {
    ...system,
    './ship-it': loadMainModule('ship-it', system, globals),
    'node:events': { EventEmitter },
    electron: { app, autoUpdater: macInstaller, ipcMain: ipc, shell: { openPath: async (target: string) => { opened.push(target); return '' } }, BrowserWindow: { getFocusedWindow: () => behavior.focused }, powerMonitor: { getSystemIdleTime: () => behavior.idleSeconds } },
    'electron-updater': { autoUpdater: updater },
    './mac-provider': { MacDevProvider: class {} },
    '../shared/mac-release': { isMacBuild },
    './account': { isMainEnvironment: () => options.main ?? true },
    './host-controller': { prefs: { get: (key: string) => preferences.get(key), set: (key: string, value: unknown) => preferences.set(key, value) } },
  }, globals)
  const tracked: AnalyticsEvent[] = []
  const updates = new Updates(host, (event) => tracked.push({ ...event }))
  const sent: { window: number; channel: string; state: UpdateState }[] = []
  // As the app starts (main/index.ts): a copy that yields to a running install does nothing else.
  const yielded = yieldsToInstall()
  if (!yielded) updates.register(() => [0, 1].map((window) => ({ webContents: { send: (channel: string, state: UpdateState) => sent.push({ window, channel, state: { ...state } }) } })))
  const emit = async (event: string, value?: unknown) => { updater.emit(event, value); await settle() }
  /** macOS's installer has unpacked and checked the download. */
  const unpacked = async () => { macInstaller.emit('update-downloaded'); await settle() }
  /** The release is downloaded and ready to install. */
  const ready = async (info: { version: string }) => {
    await emit('update-downloaded', info)
    if (platform === 'darwin') await unpacked()
  }
  const tick = async (ms: number) => {
    for (const [id, entry] of [...timers]) {
      if (entry.ms === ms && timers.has(id)) await entry.callback()
    }
    await settle()
  }
  /** What the person is told of an update that went wrong. */
  const problem = () => updates.state.error && { ...updates.state.error }
  return { updates, tracked, yielded, problem, app, host, ipc, handlers, updater, calls, opened, spawned, behavior, preferences, sent, timers, shipIt, emit, unpacked, ready, tick, now: () => now, advance: (ms: number) => { now += ms } }
}
