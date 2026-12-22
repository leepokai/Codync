import { execFile, execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { existsSync, mkdirSync, promises as fs, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, platform, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { app } from 'electron'
import type { HostState, LocalHost } from '../shared/ipc'
import { unregisterScreenAgent } from './screen'
import { identity } from './environment'
import { hostEnvironmentError } from '../shared/environment'
import { buildKey, healthProbe, hostProblem, slowInstallSeconds, STARTING_LIMIT_MS, type Health, type HealthProbe, type HostSetupStage, type SetupProblem } from '../shared/host-setup'
import { launchAtLogin } from './login-item'

/** `CODYNC_PORT` / `CODYNC_HOME` point the app at a dev host started with `codync-host serve`. */
export const devPort = process.env.CODYNC_PORT ? Number(process.env.CODYNC_PORT) : null
export const port = devPort ?? identity.port
export const dataDir = process.env.CODYNC_HOME ?? join(homedir(), identity.dataFolder)
if (identity.environment === 'dev' && (port === 19222 || resolve(dataDir) === resolve(homedir(), '.codync'))) {
  throw new Error('Codync Dev requires its own host port and data directory.')
}
export const baseURL = `http://127.0.0.1:${port}`

/** This app's own host; `app` tells it the app is open to carry out an update request. */
export async function fetchHealth(url = baseURL, timeoutMs = 2000): Promise<Health | null> {
  const probe = await probeHealth(url, timeoutMs)
  return probe.kind === 'host' ? probe.health : null
}

/** Whether anything answers on the host's port, and whether that's a Codync host. */
async function probeHealth(url: string, timeoutMs: number): Promise<HealthProbe> {
  let res: Response
  try {
    res = await fetch(`${url}/health?app=true`, { signal: AbortSignal.timeout(timeoutMs) })
  } catch {
    return healthProbe(null, null)
  }
  // A body that isn't JSON is another program's answer.
  return healthProbe(res.status, await res.json().catch(() => null))
}

export function run(bin: string, args: string[]): Promise<{ status: number; output: string }> {
  return new Promise((resolve) => {
    // A command that never finishes would leave the window on "Starting the host…" for good.
    execFile(bin, args, { maxBuffer: 8 * 1024 * 1024, windowsHide: true, timeout: 120_000 }, (error, stdout, stderr) => {
      const status = error ? (typeof error.code === 'number' ? error.code : 1) : 0
      resolve({ status, output: `${stdout}${stderr}`.trim() || (error?.killed ? `codync-host ${args[0]} didn't finish within 2 minutes.` : '') })
    })
  })
}

const isMac = platform() === 'darwin'
const isWindows = platform() === 'win32'
/** macOS and Windows ship the host inside the app; Linux uses the installed one. */
export const bundlesHost = isMac || isWindows

/** The service definition `codync-host install` wrote (`null`: not installed). */
function serviceDefinition(): string | null {
  try {
    if (isWindows) return runKeyValue()
    const file = isMac
      ? join(homedir(), `Library/LaunchAgents/${identity.hostLabel}.plist`)
      : join(homedir(), `.config/systemd/user/${identity.systemdUnit}`)
    return readFileSync(file, 'utf8')
  } catch {
    return null
  }
}

/**
 * The per-user Run key value that starts the host at sign-in. `reg export` writes UTF-16, where
 * `reg query` prints in the console's code page (GBK, Shift-JIS…) and mangles non-ASCII paths.
 */
function runKeyValue(): string | null {
  const file = join(tmpdir(), `codync-run-${process.pid}.reg`)
  try {
    execFileSync('reg', ['export', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', file, '/y'], { stdio: 'ignore', windowsHide: true })
    // `"CodyncHost"="\"C:\\…\\codync-hostw.exe\" serve --port 19222"`, with `\` and `"` escaped.
    const line = readFileSync(file, 'utf16le').split(/\r?\n/).find((l) => l.startsWith(`"${identity.windowsService}"=`))
    return line?.replace(/\\(.)/g, '$1') ?? null
  } finally {
    rmSync(file, { force: true })
  }
}

const serviceInstalled = () => serviceDefinition() !== null

/** A failed check of the host's binary, and the `host_setup_failed` stage it counts as. */
class SetupError extends Error {
  constructor(readonly stage: HostSetupStage, message: string) {
    super(message)
  }
}

/** A failure of getting a working host, without its message: what `host_setup_failed` reports. */
export type SetupFailure = Omit<SetupProblem, 'message'>

/**
 * Manages the local codync-host (binary, background service, health): bundled with the app,
 * else a Homebrew / cargo install. `setupFailed`: it couldn't get a working host; `installSlow`: an install that
 * worked took a minute or more;
 * `updateRequested`: another device asked this computer to update.
 */
export class HostController extends EventEmitter<{ change: []; setupFailed: [failure: SetupFailure]; installSlow: [seconds: number]; updateRequested: []; loginStartFailed: [on: boolean] }> {
  state: HostState = { kind: 'starting' }
  local: LocalHost | null = null
  private loop: NodeJS.Timeout | null = null
  private generation = 0
  private installing = false
  /** The other builds of the host this connection already replaced (`buildKey`), each once. */
  private replaced = new Set<string>()
  private expectedHash: string | null = null
  private failures = 0
  /** When the host first answered that it is starting, in this run of checks (`null`: it isn't). */
  private startingSince: number | null = null
  private preparingForUpdate = false
  /** A full Quit stopping the host: nothing starts it again until the app opens anew. */
  private quitting: Promise<boolean> | null = null
  /** The update request already passed on to the app's updater. */
  private updateRequest: number | null = null

  get binary(): string | null {
    const candidates = [
      app.isPackaged && isMac ? join(process.resourcesPath, 'codync-host') : null,
      app.isPackaged && isWindows ? join(process.resourcesPath, 'codync-host.exe') : null,
      process.env.CODYNC_HOST_BIN ?? null,
      ...(identity.environment === 'dev' ? [
        join(__dirname, '../../build/native/codync-host'),
        join(__dirname, '../../../../host/target/debug/codync-host'),
        join(homedir(), '.local/bin/codync-dev-host'),
      ] : [
        join(homedir(), '.local/bin/codync-host'),
        '/opt/homebrew/bin/codync-host',
        '/usr/local/bin/codync-host',
        '/usr/bin/codync-host',
        join(homedir(), '.cargo/bin/codync-host'),
      ]),
    ]
    return candidates.find((c): c is string => !!c && existsSync(c)) ?? null
  }

  get logPath() {
    return join(dataDir, 'host.log')
  }

  private setState(state: HostState) {
    this.state = state
    this.emit('change')
  }

  private setupFailed(failure: SetupFailure, state: HostState) {
    this.emit('setupFailed', failure)
    this.setState(state)
  }

  private setLocal(local: LocalHost | null) {
    this.local = local
    this.emit('change')
  }

  start() {
    void this.refresh(true)
  }

  private uninstalled() {
    return prefs.get('hostUninstalled') === true
  }

  async refresh(launch = false) {
    if (this.preparingForUpdate || this.quitting !== null) return
    if (!this.binary && devPort === null) return this.setupFailed({ stage: 'missing_binary' }, { kind: 'missingBinary' })
    if (devPort === null && prefs.get('hostRestartAfterAppUpdate') === true && serviceInstalled()) return this.install()
    if (devPort === null && !serviceInstalled()) {
      // The app is the way to run the host: set it up right away, unless the user took it out.
      if (this.uninstalled()) return this.setState({ kind: 'notInstalled' })
      // Security software can drop the Run entry while the host `install` started keeps running
      // (`connect` still replaces a host that isn't this app's). The app's first request can take
      // seconds on a cold start; a host that isn't running refuses at once, so waiting costs nothing.
      if (isWindows && await fetchHealth(baseURL, 15_000)) return this.connect()
      return this.install()
    }
    // A service left by another copy of the app (moved, deleted or replaced) can't start this
    // app's host; the health check only catches that once something answers.
    if (devPort === null && this.binary && !serviceRuns(this.binary) && !this.uninstalled()) return this.install()
    // A disabled service still has its definition after reboot. Start it on the first manual launch.
    if (launch && this.ownsService && !this.uninstalled() && (await probeHealth(baseURL, 15_000)).kind === 'none') {
      return this.install()
    }
    void this.syncLoginStart()
    this.connect()
  }

  private async verifyBinary(bin: string) {
    const result = await run(bin, ['compat'])
    if (result.status !== 0) throw new SetupError('verify', result.output || 'Cannot verify the host environment.')
    const info = JSON.parse(result.output) as { environment?: string }
    const mismatch = hostEnvironmentError(identity.environment, info.environment)
    if (mismatch) throw new SetupError('environment', mismatch)
  }

  /** A service operation must never invoke the other environment's binary. */
  async install() {
    const bin = this.binary
    if (this.preparingForUpdate || this.quitting !== null || this.installing || !bin || devPort !== null) return
    this.installing = true
    this.stopLoop()
    prefs.set('hostUninstalled', false)
    this.setState({ kind: 'starting' })
    try {
      await this.verifyBinary(bin)
      const started = Date.now()
      const result = await run(bin, ['install', '--port', String(port)])
      if (result.status !== 0) {
        this.setupFailed({ stage: 'install' }, { kind: 'failed', message: result.output || 'Install failed' })
      } else {
        const slow = slowInstallSeconds(Date.now() - started)
        if (slow !== null) this.emit('installSlow', slow)
        await sleep(1000)
        void this.syncLoginStart()
        this.connect()
      }
    } catch (error) {
      // Only the binary's checks throw here (unreadable `compat` output too).
      this.setupFailed({ stage: error instanceof SetupError ? error.stage : 'verify' }, { kind: 'failed', message: error instanceof Error ? error.message : String(error) })
    } finally {
      this.installing = false
    }
  }

  restart() {
    if (devPort !== null) {
      this.setState({ kind: 'failed', message: 'Restart the manually started development host in its terminal.' })
      return
    }
    this.replaced.clear()
    void this.install()
  }

  /** One loopback API call from the main process; throws when the host isn't running. */
  async call<T>(method: string, params: object = {}, timeoutMs = 5000): Promise<T> {
    const local = this.local
    if (!local) throw new Error('The host isn’t running')
    const res = await fetch(`${local.baseURL}/api/${method}`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${local.token}`, 'Content-Type': 'application/json' },
      body: JSON.stringify(params),
      signal: AbortSignal.timeout(timeoutMs),
    })
    if (!res.ok) throw new Error(`${method}: HTTP ${res.status}`)
    return (await res.json()) as T
  }

  async uninstall(): Promise<boolean> {
    const bin = this.binary
    if (!bin || devPort !== null) return false
    try {
      await this.verifyBinary(bin)
      this.stopLoop()
      const result = await run(bin, ['uninstall'])
      if (result.status !== 0) throw new Error(result.output || 'Uninstall failed')
      prefs.set('hostUninstalled', true)
      this.setLocal(null)
      this.setState({ kind: 'notInstalled' })
      return true
    } catch (error) {
      this.setState({ kind: 'failed', message: error instanceof Error ? error.message : String(error) })
      return false
    }
  }

  /**
   * Whether the app owns this host's service: the host it runs from inside it (macOS and Windows). A full Quit stops
   * it, and it starts at login only with the app's Open at login. A host started by hand, or Linux's installed one,
   * is left alone.
   */
  get ownsService() {
    return devPort === null && bundlesHost && this.binary !== null && serviceInstalled()
  }

  /**
   * Starts the host at login only when the app opens at login (`codync-host login`), so no host runs at login
   * without the app that updates it (docs/guides/updates.md#at-login). Run at each launch, after an install and
   * when Open at login changes; `loginStartFailed` reports a failure.
   */
  async syncLoginStart() {
    const bin = this.binary
    if (!bin || !this.ownsService) return
    const on = launchAtLogin()
    const result = await run(bin, ['login', on ? 'on' : 'off'])
    if (result.status === 0) return
    console.error('login: could not set whether the host starts at login', result.output)
    this.emit('loginStartFailed', on)
  }

  /**
   * The app's full Quit: stops the host and its agents and removes its service, so it doesn't start at login
   * (`codync-host quit`). The next launch installs it again (`refresh`). Whether it stopped.
   */
  quit(): Promise<boolean> {
    this.quitting ??= (async () => {
      const bin = this.binary
      if (!bin) return false
      this.stopLoop()
      const result = await run(bin, ['quit'])
      if (result.status !== 0) {
        console.error('quit: the host could not be stopped', result.output)
        return false
      }
      this.setLocal(null)
      return true
    })()
    return this.quitting
  }

  /**
   * Stops the service before the app replaces itself; `resumeAfterCancelledUpdate` undoes it.
   * macOS and Windows: there the host runs from inside the app (and Windows can't replace a
   * running program). Linux uses the installed host, which an app update leaves alone.
   */
  async prepareForUpdate() {
    if (devPort !== null || !bundlesHost) return
    if (this.installing) throw new Error('The host is being installed. Try again when it finishes.')
    this.preparingForUpdate = true
    if (serviceInstalled()) prefs.set('hostRestartAfterAppUpdate', true)
    this.stopLoop()
    unregisterScreenAgent()
    const bin = this.binary
    if (!bin) throw new Error('The bundled host is missing.')
    await this.verifyBinary(bin)
    const result = await run(bin, ['stop'])
    if (result.status !== 0) throw new Error(result.output || 'The old host could not be stopped.')
    // It no longer answers: what waits for it (`hostAttached`, such as an install failure's `app_update_failed`)
    // waits until it runs again instead of calling a stopped host.
    this.setLocal(null)
  }

  resumeAfterCancelledUpdate() {
    if (!this.preparingForUpdate) return
    this.preparingForUpdate = false
    this.quitting = null
    if (serviceInstalled()) void this.install()
    else void this.refresh()
  }

  async isIdleForUpdate(): Promise<boolean> {
    if (this.installing || this.preparingForUpdate || devPort !== null) return false
    // Ask the host first: on Windows its Run entry can be gone while it keeps working.
    const health = await fetchHealth()
    return health ? health.busy === false : !serviceInstalled()
  }

  private stopLoop() {
    this.generation++
    if (this.loop) clearTimeout(this.loop)
    this.loop = null
  }

  /** Watches the host's health; the renderer's store handles the event stream itself. */
  private connect() {
    if (this.preparingForUpdate || this.quitting !== null) return
    this.stopLoop()
    const generation = this.generation
    this.failures = 0
    this.startingSince = null
    const tick = async () => {
      if (generation !== this.generation) return
      const problem = await this.attachLocal()
      // It may have started a reinstall (a stale build), which connects on its own.
      if (generation !== this.generation) return
      if (problem?.reason !== 'starting') this.startingSince = null
      if (!problem) {
        this.failures = 0
        this.setState({ kind: 'running' })
        if (devPort === null && prefs.get('hostRestartAfterAppUpdate') === true) prefs.set('hostRestartAfterAppUpdate', false)
      } else if (problem.reason === 'starting') {
        // A host still starting (many bots) isn't one that doesn't answer: waited for, up to its own limit.
        this.failures = 0
        this.startingSince ??= Date.now()
        if (Date.now() - this.startingSince >= STARTING_LIMIT_MS) {
          const { message, ...failure } = problem
          this.setupFailed(failure, { kind: 'failed', message })
        } else if (this.state.kind !== 'running') this.setState({ kind: 'starting' })
      } else {
        this.failures++
        // The other environment's host doesn't become this one's by waiting: shown right away.
        if (problem.stage === 'environment' || this.failures > 5) {
          const { message, ...failure } = problem
          this.setupFailed(failure, { kind: 'failed', message })
        }
        else if (this.state.kind !== 'running') this.setState({ kind: 'starting' })
      }
      if (generation === this.generation) this.loop = setTimeout(tick, 5000)
    }
    void (async () => {
      const bin = this.binary
      if (bin && devPort === null) this.expectedHash = await hashFile(bin)
      void tick()
    })()
  }

  /** Attaches the local host once it answers, and again when its token or identity changed; else says why not. */
  private async attachLocal(): Promise<SetupProblem | null> {
    const probe = await probeHealth(baseURL, 2000)
    const token = await readToken()
    const bin = devPort === null ? this.binary : null
    // An unreadable host may be a passing lock (an update, antivirus): tried again on each check.
    if (bin && !this.expectedHash) this.expectedHash = await hashFile(bin)
    const check = () => hostProblem({
      probe,
      environment: identity.environment,
      port,
      token,
      tokenPath: join(dataDir, 'token'),
      // A rebuild can change the host without changing the release version.
      own: devPort === null ? { hash: bin ? this.expectedHash : null, path: bin ? resolved(bin) : '' } : null,
      windows: isWindows,
    })
    let problem = check()
    if (problem?.reason === 'other_build' && probe.kind === 'host' && bin && !this.replaced.has(buildKey(probe.health))) {
      // This app's host may have changed since the check began (an update, a rebuild): read it again
      // first, keeping the last good hash when it can't be read just then.
      this.expectedHash = (await hashFile(bin)) ?? this.expectedHash
      problem = check()
      if (problem?.reason === 'other_build') {
        // Replaced right away, once per build: `install` stops the old service and waits for it to exit
        // before starting this app's. One that survives it isn't a service this app can stop.
        this.replaced.add(buildKey(probe.health))
        void this.install()
      }
    }
    if (problem) return problem
    // No problem means a host answered with a token (`hostProblem`).
    if (probe.kind !== 'host' || !token) return null
    this.replaced.clear()
    this.relayUpdateRequest(probe.health)
    if (this.local?.computerId === probe.health.computerId && this.local.token === token) return null
    this.setLocal({ computerId: probe.health.computerId, baseURL, token })
    return null
  }

  /** Passes each new update request on to the app's updater, once. */
  private relayUpdateRequest(health: Health) {
    if (!health.updateRequested || health.updateRequested === this.updateRequest) return
    this.updateRequest = health.updateRequested
    this.emit('updateRequested')
  }
}

async function readToken(): Promise<string | null> {
  try {
    return (await fs.readFile(join(dataDir, 'token'), 'utf8')).trim() || null
  } catch {
    return null
  }
}

async function hashFile(path: string): Promise<string | null> {
  try {
    return createHash('sha256').update(await fs.readFile(path)).digest('hex')
  } catch {
    return null
  }
}

/** The OS's own resolution, like the host's `canonicalize` (JS `realpathSync` keeps 8.3 names and the input's case). */
function resolved(path: string) {
  try {
    return realpathSync.native(path)
  } catch {
    return path
  }
}

/** Whether the installed service starts this binary. */
function serviceRuns(bin: string) {
  const service = serviceDefinition()
  if (service === null) return false
  // Windows' service starts the launcher next to the host (codync-hostw.exe).
  const runs = (path: string) => service.includes(isWindows ? path.replace(/codync-host\.exe$/, identity.supervisor) : path)
  // A Mac service written before it named this app gets no Local Network access: write it again.
  // A host outside an app (a development build) has no app to name.
  if (isMac && bin.includes('.app/') && !service.includes('<key>AssociatedBundleIdentifiers</key>')) return false
  return runs(bin) || runs(resolved(bin))
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

/** Main-process preferences (a small JSON file in the app's data folder). */
export const prefs = (() => {
  const file = () => join(app.getPath('userData'), 'host-prefs.json')
  let cache: Record<string, unknown> | null = null
  const load = () => {
    if (cache) return cache
    try {
      cache = JSON.parse(readFileSync(file(), 'utf8')) as Record<string, unknown>
    } catch {
      cache = {}
    }
    return cache
  }
  return {
    get: (key: string) => load()[key],
    set: (key: string, value: unknown) => {
      const data = load()
      data[key] = value
      // Synchronous: a marker set right before the app quits (an update install) must be on disk.
      try {
        mkdirSync(app.getPath('userData'), { recursive: true })
        writeFileSync(file(), JSON.stringify(data))
      } catch (error) {
        console.error(`prefs: couldn't save ${key}:`, error)
      }
    },
  }
})()
