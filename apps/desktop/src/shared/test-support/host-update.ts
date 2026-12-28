import { EventEmitter } from 'node:events'
import * as crypto from 'node:crypto'
import * as path from 'node:path'
import { environmentProfile, hostEnvironmentError } from '../environment.ts'
import * as hostSetup from '../host-setup.ts'
import { loadMainModule, settle } from './main-module.ts'

export function hostUpdateFixture(options: { environment?: 'main' | 'dev'; platform?: string; devPort?: string; installed?: boolean; missingBinary?: boolean; restartMarker?: boolean } = {}) {
  const identity = environmentProfile(options.environment ?? 'main')
  const platform = options.platform ?? 'darwin'
  const binary = platform === 'win32' ? '/bundle/codync-host.exe' : platform === 'linux' ? '/home/test/.local/bin/codync-host' : '/bundle/codync-host'
  const binaryBytes = Buffer.from('new signed host fixture')
  const persisted: Record<string, unknown> = { hostRestartAfterAppUpdate: options.restartMarker ?? false }
  const calls: string[][] = []
  const order: string[] = []
  const fetched: string[] = []
  /** `codync-host login on|off` runs, apart from the service commands the update tests follow. */
  const logins: string[] = []
  const timers = new Map<number, { callback: () => void; ms: number }>()
  let timerId = 0
  const behavior = {
    stopStatus: 0,
    installStatus: 0,
    installed: options.installed ?? true,
    busy: false,
    updateRequested: null as number | null,
    reachable: true,
    wrongBinary: false,
    /** Another program answers on the host's port. */
    portTaken: false,
    tokenReadable: true,
    binaryReadable: true,
    binaryEnvironment: identity.environment as string,
    runningEnvironment: identity.environment as string,
    /** The app's Open at login. */
    launchAtLogin: false,
    loginStatus: 0,
  }
  const service = () => {
    if (!behavior.installed) throw new Error('No service')
    return binary.replace(/codync-host\.exe$/, identity.supervisor)
  }
  /** What `reg export` writes for the Run key: the value with backslashes and quotes escaped. */
  const runKeyExport = () => {
    const escape = (text: string) => text.replace(/[\\"]/g, '\\$&')
    return `\uFEFFWindows Registry Editor Version 5.00\r\n\r\n"${identity.windowsService}"="${escape(`"${service()}" serve --port 19222`)}"\r\n`
  }
  const fs = {
    existsSync: (name: string) => !options.missingBinary && name === binary,
    realpathSync: (name: string) => name,
    readFileSync: (name: string) => name.endsWith('host-prefs.json') ? JSON.stringify(persisted) : name.endsWith('.reg') ? runKeyExport() : service(),
    rmSync: () => {},
    mkdirSync: () => {},
    writeFileSync: (_name: string, value: string) => { Object.assign(persisted, JSON.parse(value)) },
    promises: {
      readFile: async (name: string) => {
        const token = name.endsWith('/token')
        if (!(token ? behavior.tokenReadable : behavior.binaryReadable)) throw new Error('EACCES')
        return token ? 'fixture-token' : binaryBytes
      },
    },
  }
  const module = loadMainModule<typeof import('../../main/host-controller.ts')>('host-controller', {
    'node:events': { EventEmitter }, 'node:crypto': crypto, 'node:path': path, 'node:fs': fs,
    'node:os': { homedir: () => '/home/test', platform: () => platform, tmpdir: () => '/tmp' },
    'node:child_process': {
      execFileSync: () => service(),
      execFile: (_bin: string, args: string[], _options: unknown, callback: (error: { code: number } | null, stdout: string, stderr: string) => void) => {
        if (args[0] === 'compat') {
          callback(null, JSON.stringify({ environment: behavior.binaryEnvironment }), '')
          return
        }
        if (args[0] === 'login') {
          logins.push(args[1]!)
          callback(behavior.loginStatus ? { code: behavior.loginStatus } : null, '', '')
          return
        }
        calls.push([...args]); order.push(args[0]!)
        const status = args[0] === 'stop' ? behavior.stopStatus : behavior.installStatus
        callback(status ? { code: status } : null, '', status ? 'service command failed' : '')
      },
    },
    electron: { app: { isPackaged: true, getPath: () => '/prefs' } },
    './environment': { identity },
    '../shared/environment': { hostEnvironmentError },
    '../shared/host-setup': hostSetup,
    './screen': { unregisterScreenAgent: () => { order.push('unregisterScreen') } },
    './login-item': { launchAtLogin: () => behavior.launchAtLogin },
  }, {
    __dirname: '/app/out/main',
    process: { env: options.devPort ? { CODYNC_PORT: options.devPort } : {}, resourcesPath: '/bundle' },
    setTimeout: (callback: () => void, ms: number) => { const id = ++timerId; timers.set(id, { callback, ms }); return id },
    clearTimeout: (id: number) => timers.delete(id),
    fetch: async (url: string) => {
      fetched.push(url)
      if (!behavior.reachable) throw new Error('Host offline')
      if (behavior.portTaken) return { ok: false, status: 404, json: async () => { throw new Error('not JSON') } }
      return { ok: true, status: 200, json: async () => ({ environment: behavior.runningEnvironment, computerId: 'fixture-computer', busy: behavior.busy, updateRequested: behavior.updateRequested, binaryPath: binary, binaryHash: behavior.wrongBinary ? 'stale' : crypto.createHash('sha256').update(binaryBytes).digest('hex') }) }
    },
  })
  const host = new module.HostController()
  const tick = async (ms: number) => {
    for (const [id, timer] of [...timers]) {
      if (timer.ms !== ms) continue
      timers.delete(id)
      timer.callback()
    }
    await settle()
  }
  return { host, prefs: module.prefs, persisted, calls, order, fetched, logins, behavior, tick }
}
