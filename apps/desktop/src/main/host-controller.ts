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
import { clientOnlyFrom, hostEnvironmentError, mayManageHostService } from '../shared/environment'
import type { HostSetupStage } from './analytics'

/** `CODYNC_PORT` / `CODYNC_HOME` point the app at a dev host started with `codync-host serve`. */
export const devPort = process.env.CODYNC_PORT ? Number(process.env.CODYNC_PORT) : null
export const port = devPort ?? identity.port
export const dataDir = process.env.CODYNC_HOME ?? join(homedir(), identity.dataFolder)
if (identity.environment === 'dev' && (port === 19222 || resolve(dataDir) === resolve(homedir(), '.codync'))) {
  throw new Error('Codync Dev requires its own host port and data directory.')
}
export const baseURL = `http://127.0.0.1:${port}`

/**
 * This app runs no host: it only reaches computers paired from a `codync://pair` link.
 * `CODYNC_CLIENT_ONLY=1` (or `true`) turns it on for a dev run; the remote-client build always does. The flag wins
 * over `CODYNC_PORT`, which the sandbox launcher always sets: asking for no host and then being given one is the
 * one thing this must not do.
 */
export const clientOnly = clientOnlyFrom(process.env.CODYNC_CLIENT_ONLY)

interface Health {
  environment?: string
  ok?: boolean
  computerId?: string
  binaryPath?: string
  binaryHash?: string
  busy?: boolean
  /** When another device asked this computer to update (`installHostUpdate`), if it's still waiting. */
  updateRequested?: number | null
}

/** This app's own host; `app` tells it the app is open to carry out an update request. */
export async function fetchHealth(url = baseURL, timeoutMs = 2000): Promise<Health | null> {
  try {
    const res = await fetch(`${url}/health?app=true`, { signal: AbortSignal.timeout(timeoutMs) })
    if (!res.ok) return null
    return (await res.json()) as Health
  } catch {
    return null
  }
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

/** A failed check of the host or its binary, and the `host_setup_failed` stage it counts as. */
class SetupError extends Error {
  constructor(readonly stage: HostSetupStage, message: string) {
    super(message)
  }
}

/**
 * Manages the local codync-host (binary, background service, health): bundled with the app,
 * else a Homebrew / cargo install. `setupFailed`: it couldn't get a working host;
 * `updateRequested`: another device asked this computer to update.
 */
export class HostController extends EventEmitter<{ change: []; setupFailed: [stage: HostSetupStage]; updateRequested: [] }> {
  state: HostState = { kind: 'starting' }
  local: LocalHost | null = null
  private loop: NodeJS.Timeout | null = null
  private generation = 0
  private installing = false
  private replacedStale = false
  private expectedHash: string | null = null
  private failures = 0
  private preparingForUpdate = false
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

  private setupFailed(stage: HostSetupStage, state: HostState) {
    this.emit('setupFailed', stage)
    this.setState(state)
  }

  private setLocal(local: LocalHost | null) {
    this.local = local
    this.emit('change')
  }

  start() {
    void this.refresh()
  }

  private uninstalled() {
    return prefs.get('hostUninstalled') === true
  }

  async refresh() {
    if (this.preparingForUpdate) return
    // A client-only app starts no host and installs none: the empty state offers a pairing link instead.
    if (clientOnly) return this.setState({ kind: 'notInstalled' })
    if (!this.binary && devPort === null) return this.setupFailed('missing_binary', { kind: 'missingBinary' })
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
    if (clientOnly) return
    if (this.preparingForUpdate || this.installing || !bin || devPort !== null) return
    this.installing = true
    this.stopLoop()
    prefs.set('hostUninstalled', false)
    this.setState({ kind: 'starting' })
    try {
      await this.verifyBinary(bin)
      const result = await run(bin, ['install', '--port', String(port)])
      if (result.status !== 0) {
        this.setupFailed('install', { kind: 'failed', message: result.output || 'Install failed' })
      } else {
        await sleep(1000)
        this.connect()
      }
    } catch (error) {
      // Only the binary's checks throw here (unreadable `compat` output too).
      this.setupFailed(error instanceof SetupError ? error.stage : 'verify', { kind: 'failed', message: error instanceof Error ? error.message : String(error) })
    } finally {
      this.installing = false
    }
  }

  restart() {
    if (clientOnly) return
    if (devPort !== null) {
      this.setState({ kind: 'failed', message: 'Restart the manually started development host in its terminal.' })
      return
    }
    this.replacedStale = false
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
    if (!bin || !mayManageHostService({ devPort, clientOnly })) return false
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
   * Stops the service before the app replaces itself; `resumeAfterCancelledUpdate` undoes it.
   * macOS and Windows: there the host runs from inside the app (and Windows can't replace a
   * running program). Linux uses the installed host, which an app update leaves alone.
   */
  async prepareForUpdate() {
    if (!bundlesHost || !mayManageHostService({ devPort, clientOnly })) return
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
  }

  resumeAfterCancelledUpdate() {
    if (!this.preparingForUpdate) return
    this.preparingForUpdate = false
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
    if (this.preparingForUpdate) return
    this.stopLoop()
    const generation = this.generation
    this.failures = 0
    const tick = async () => {
      if (generation !== this.generation) return
      const problem = await this.attachLocal()
      // It may have started a reinstall (a stale build), which connects on its own.
      if (generation !== this.generation) return
      if (!problem) {
        this.failures = 0
        this.setState({ kind: 'running' })
        if (devPort === null && prefs.get('hostRestartAfterAppUpdate') === true) prefs.set('hostRestartAfterAppUpdate', false)
      } else {
        this.failures++
        // The other environment's host doesn't become this one's by waiting: shown right away.
        if (problem.stage === 'environment' || this.failures > 5) this.setupFailed(problem.stage, { kind: 'failed', message: problem.message })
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
  private async attachLocal(): Promise<SetupError | null> {
    const health = await fetchHealth()
    if (!health?.computerId) return new SetupError('not_responding', "The host isn't responding. See the log for details.")
    const mismatch = hostEnvironmentError(identity.environment, health.environment)
    if (mismatch) return new SetupError('environment', mismatch)
    const token = await readToken()
    if (!token) return new SetupError('not_responding', `The host is running, but its token (${join(dataDir, 'token')}) can't be read.`)
    if (devPort === null) {
      // A rebuild can change the host without changing the release version.
      const bin = this.binary
      if (!this.expectedHash || !bin) return new SetupError('not_responding', "Couldn't read this app's host to check the one that's running.")
      const matches = health.binaryHash === this.expectedHash && samePath(health.binaryPath, resolved(bin))
      if (!matches) {
        if (!this.replacedStale) {
          this.replacedStale = true
          void this.install()
        }
        return new SetupError('not_responding', "Another build of the host is running, not this app's. Try again to replace it.")
      }
    }
    this.relayUpdateRequest(health)
    if (this.local?.computerId === health.computerId && this.local.token === token) return null
    this.setLocal({ computerId: health.computerId, baseURL, token })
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

/** Windows paths ignore case. */
const samePath = (a: string | undefined, b: string) => (isWindows ? a?.toLowerCase() === b.toLowerCase() : a === b)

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
