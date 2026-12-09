import { identity } from './environment'
import { spawn, type ChildProcess } from 'node:child_process'
import { existsSync, promises as fs, readFileSync } from 'node:fs'
import { createServer, type Server, type Socket } from 'node:net'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { app, dialog, ipcMain, type BrowserWindow } from 'electron'
import { dataDir } from './host-controller'
import { isWindowsShell, type RemoteShell, type SSHAttachment, type SSHMessage, type SSHProfile, type SSHState, type SSHStatus, sshMessage } from '../shared/ssh'
import { bridgeArguments, codyncKnownHosts, infoArguments, installArguments, installOutput, installSteps, keyscanArguments, knownHostsFiles, needsLinger, probeArguments, resolveArguments, sentinelArguments, tunnelArguments } from './ssh-command'
import { authRefused, consistent, hostKeys, knownHostsLines, knownHostsName, parseConfig, readInfo, usesProxy } from './ssh-parse'
import { KEYGEN, KEYSCAN, SSH, killOrphanTunnels, lastLine, missingTools, resolveConfig, run, scanHostKeys, signInKex, sshListens } from './ssh-process'
import { targetComputerChanged, validate } from './ssh-profile'
import { RemoteShells } from './ssh-shells'
import { attemptStatus } from './ssh-attempt'
import type { AnalyticsEvent, SSHProblem } from '../shared/analytics'

// SSH computers: profiles, host key checks and one
// OpenSSH tunnel per connected profile. Arguments are always an argv array, never a shell string.

const home = homedir()

// MARK: processes

/** Binds port 0 on loopback to learn a free port. */
function freeLocalPort(): Promise<number | null> {
  return new Promise((resolve) => {
    const server = createServer()
    server.once('error', () => resolve(null))
    server.listen(0, '127.0.0.1', () => {
      const address = server.address()
      server.close(() => resolve(typeof address === 'object' && address ? address.port : null))
    })
  })
}

/**
 * The process-shaped owner of a container tunnel: the desktop owns the local listener, while a
 * long-running SSH connection supplies liveness. Either ending ends every per-connection bridge.
 */
class ContainerTunnel {
  readonly pid = undefined
  exitCode: number | null = null
  signalCode: NodeJS.Signals | null = null
  private finished = false
  private exitCallbacks: (() => void)[] = []

  constructor(
    private server: Server,
    private sentinel: ChildProcess,
    private connections: Set<ChildProcess>,
    private sockets: Set<Socket>,
  ) {
    sentinel.once('exit', (code, signal) => this.finish(code, signal))
    // A spawn failure has no exit to wait for.
    sentinel.once('error', () => this.finish(1, null))
    server.once('error', () => this.finish(1, null))
  }

  once(event: 'exit', callback: () => void) {
    if (event !== 'exit') return
    // Like a child process whose exit already fired, except the owner can still report it: a tunnel
    // that dies during the first health check must not become a connected zombie when it is registered.
    if (this.finished) queueMicrotask(callback)
    else this.exitCallbacks.push(callback)
  }

  kill() {
    this.finish(null, 'SIGTERM')
  }

  private finish(code: number | null, signal: NodeJS.Signals | null) {
    if (this.finished) return
    this.finished = true
    this.exitCode = code
    this.signalCode = signal
    this.server.close()
    if (this.sentinel.exitCode === null && this.sentinel.signalCode === null && !this.sentinel.killed) this.sentinel.kill()
    for (const child of this.connections) if (!child.killed) child.kill()
    for (const socket of this.sockets) socket.destroy()
    queueMicrotask(() => {
      for (const callback of this.exitCallbacks.splice(0)) callback()
    })
  }
}

type TunnelProcess = ChildProcess | ContainerTunnel

async function healthOf(baseURL: string, timeoutMs: number): Promise<{ computerId?: string } | null> {
  try {
    const res = await fetch(`${baseURL}/health`, { signal: AbortSignal.timeout(timeoutMs) })
    return res.ok ? ((await res.json()) as { computerId?: string }) : null
  } catch {
    return null
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

// MARK: the manager

/** `problem`: why a retry waits, for `ssh_connect_problem`. */
type Outcome = { kind: 'attached' } | { kind: 'stop'; status: SSHStatus; problem?: SSHProblem } | { kind: 'retry'; message: SSHMessage; problem?: SSHProblem }
interface Token {
  cancelled: boolean
}

const signInRefused = (p: SSHProfile) =>
  sshMessage("{name} refused the key. Codync signs in with an SSH key (ssh-agent or the key file) and can't type a password or passphrase; make `ssh {name}` work in Terminal without prompting, then connect again.", { name: p.host })

class SSHComputers {
  profiles: SSHProfile[] = []
  private status = new Map<string, SSHStatus>()
  private attachments = new Map<string, SSHAttachment>()
  private tunnels = new Map<string, TunnelProcess>()
  private tasks = new Map<string, Token>()
  private backoff = new Map<string, number>()
  private connectedAt = new Map<string, number>()
  /** Host key lines waiting for the user's "Trust and connect". */
  private pendingKeys = new Map<string, string[]>()
  /** Installed here, but the host stops at logout until the user enables linger with sudo. */
  private needsLinger = new Set<string>()
  /** The last `ssh_connect_problem` sent per profile, so a computer that stays away is counted once. */
  private problems = new Map<string, SSHProblem>()
  private shells = new RemoteShells((p, kex) => run(SSH, probeArguments(p, home, kex, dataDir)))

  /** `track`: `ssh_step_after_disconnect` when a cancelled attempt reached a status it no longer owns, and `ssh_connect_problem`. */
  constructor(private file: string, private emit: (s: SSHState) => void, private track: (event: AnalyticsEvent) => void) {
    try {
      this.profiles = JSON.parse(readFileSync(file, 'utf8')) as SSHProfile[]
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') console.error('ssh: could not read the saved profiles', error)
    }
  }

  get state(): SSHState {
    return { profiles: this.profiles, status: Object.fromEntries(this.status), attachments: [...this.attachments.values()], needsLinger: [...this.needsLinger] }
  }

  private changed() {
    this.emit(this.state)
  }

  private setStatus(id: string, s: SSHStatus) {
    this.status.set(id, s)
    this.changed()
  }

  async connectAll() {
    // Before this copy has tunnels of its own, so only leftovers from an earlier copy match.
    if (this.tunnels.size === 0 && this.tasks.size === 0) await killOrphanTunnels(dataDir)
    for (const p of this.profiles) if (!this.tasks.has(p.id) && !this.tunnels.has(p.id)) this.connect(p.id)
  }

  save(profile: SSHProfile): string | null {
    const old = this.profiles.find((p) => p.id === profile.id)
    // A different address or container command may be a different computer: learn its identity again.
    const p = old && targetComputerChanged(old, profile) ? { ...profile, computerId: null } : profile
    const problem = validate(p)
    if (problem) return problem
    if (old) {
      this.disconnect(p.id)
      this.shells.forget(p.id)
      this.profiles = this.profiles.map((x) => (x.id === p.id ? p : x))
    } else {
      this.profiles = [...this.profiles, p]
    }
    this.persist()
    this.connect(p.id)
    return null
  }

  remove(id: string) {
    this.disconnect(id)
    this.profiles = this.profiles.filter((p) => p.id !== id)
    this.status.delete(id)
    this.backoff.delete(id)
    this.needsLinger.delete(id)
    this.problems.delete(id)
    this.shells.forget(id)
    this.persist()
    this.changed()
  }

  /** The user's Connect: tries at once, without the backoff a computer that was away built up, on a new tunnel. */
  reconnect(id: string) {
    this.backoff.delete(id)
    this.stopTunnel(id)
    this.connect(id)
  }

  connect(id: string) {
    const old = this.tasks.get(id)
    if (old) old.cancelled = true
    const token: Token = { cancelled: false }
    this.tasks.set(id, token)
    void this.run(id, token)
  }

  /** Ends the tunnel for this session (bots on it go away until the next connect). */
  disconnect(id: string) {
    const task = this.tasks.get(id)
    if (task) task.cancelled = true
    this.tasks.delete(id)
    this.stopTunnel(id)
    this.setStatus(id, { kind: 'idle' })
  }

  disconnectAll() {
    for (const id of new Set([...this.tunnels.keys(), ...this.tasks.keys()])) this.disconnect(id)
  }

  /** The user compared the fingerprints: remember the key in Codync's known_hosts and go on. */
  async trustHostKey(id: string) {
    const lines = this.pendingKeys.get(id)
    if (this.status.get(id)?.kind !== 'confirmHostKey' || !lines) return
    try {
      await fs.mkdir(dataDir, { recursive: true, mode: 0o700 })
      await fs.appendFile(codyncKnownHosts(dataDir), lines.join('\n') + '\n', { mode: 0o600 })
    } catch (e) {
      return this.setStatus(id, { kind: 'failed', message: sshMessage("Couldn't save the host key.", {}, e instanceof Error ? e.message : String(e)) })
    }
    this.pendingKeys.delete(id)
    this.connect(id)
  }

  /**
   * Install on a `notInstalled` card: the released host and its service over SSH, then a connection. Only
   * the production app: there's no released development host.
   */
  async install(id: string) {
    const profile = this.profiles.find((p) => p.id === id)
    if (!profile || this.status.get(id)?.kind !== 'notInstalled' || identity.environment !== 'main') return
    // Windows has no host-only installer: the host comes with the desktop app, which the card says to install there.
    if (isWindowsShell(this.shells.get(id))) return
    // A container carries its host already; the stock installer would land on the SSH computer outside it.
    if (profile.hostCommandPrefix) return
    const token: Token = { cancelled: false }
    this.tasks.set(id, token)
    this.needsLinger.delete(id)
    // Leaves `notInstalled` before the first await, so a second install can't pass the guard above.
    this.setStatus(id, { kind: 'installing', step: installSteps[0].title })
    const kex = await signInKex(await resolveConfig(profile))
    if (token.cancelled) return
    for (const step of installSteps) {
      this.setStatus(id, { kind: 'installing', step: step.title })
      const result = await run(SSH, installArguments(profile, step.kind, home, kex, dataDir), undefined, step.timeout)
      // Disconnected meanwhile; the remote step finishes on its own.
      if (token.cancelled) return
      if (result.status !== 0) {
        this.tasks.delete(id)
        return this.setStatus(id, { kind: 'notInstalled', failure: { output: installOutput(result.stdout, result.stderr) } })
      }
      if (needsLinger(result.stdout)) this.needsLinger.add(id)
    }
    this.connect(id)
  }

  // MARK: connecting

  private async run(id: string, token: Token) {
    while (!token.cancelled) {
      const profile = this.profiles.find((p) => p.id === id)
      if (!profile) return
      const outcome = await this.attach(profile, token)
      // Disconnected or replaced meanwhile: the newer task owns the state now.
      if (token.cancelled) return
      switch (outcome.kind) {
        case 'attached':
          this.backoff.delete(id)
          this.problems.delete(id)
          this.tasks.delete(id)
          return
        case 'stop':
          this.tasks.delete(id)
          if (outcome.problem) this.noteProblem(id, outcome.problem)
          else if (outcome.status.kind === 'notInstalled') this.noteProblem(id, 'not_installed')
          return this.setStatus(id, outcome.status)
        case 'retry': {
          if (outcome.problem) this.noteProblem(id, outcome.problem)
          const delay = this.backoff.get(id) ?? 1
          this.backoff.set(id, Math.min(delay * 2, 30))
          this.setStatus(id, { kind: 'retrying', message: outcome.message })
          // Full jitter, like the device relay backoff.
          await sleep(1000 * (0.5 + Math.random() * Math.max(0, delay - 0.5)))
        }
      }
    }
  }

  private noteProblem(id: string, problem: SSHProblem) {
    if (this.problems.get(id) === problem) return
    this.problems.set(id, problem)
    this.track({ event: 'ssh_connect_problem', problem })
  }

  private async attach(profile: SSHProfile, token: Token): Promise<Outcome> {
    const id = profile.id
    const stop = (status: SSHStatus): Outcome => ({ kind: 'stop', status })
    const idle = stop({ kind: 'idle' })
    const show = attemptStatus(token, (status: SSHStatus) => this.setStatus(id, status), () => this.track({ event: 'ssh_step_after_disconnect' }))
    const unreachable = (message: SSHMessage): Outcome => ({ kind: 'retry', message, problem: 'unreachable' })
    const problem = missingTools() ?? validate(profile)
    if (problem) return stop({ kind: 'failed', message: sshMessage(problem) })
    show({ kind: 'connecting', step: 'Reading SSH settings…' })
    const config = await run(SSH, resolveArguments(profile))
    if (token.cancelled) return idle
    const resolved = config.status === 0 ? parseConfig(config.stdout) : null
    if (!resolved) return stop({ kind: 'failed', message: sshMessage("SSH couldn't read the settings for {name}.", { name: profile.host }, lastLine(config.stderr)) })
    const name = knownHostsName(resolved)
    const kex = await signInKex(resolved)

    // Host key (never by reading ssh's error text).
    const recorded = await this.recordedKeys(name)
    if (recorded.size === 0) {
      if (usesProxy(resolved)) {
        return stop({ kind: 'failed', message: sshMessage('{name} goes through a jump host. Connect once with ssh in Terminal to confirm its host key, then try again.', { name: profile.host }) })
      }
      show({ kind: 'connecting', step: 'Reading the host key…' })
      const lines = knownHostsLines(await scanHostKeys(resolved), name)
      if (lines.length === 0) return unreachable(sshMessage("Can't reach {address}.", { address: `${resolved.hostname}:${resolved.port}` }))
      const prints = await run(KEYGEN, ['-l', '-f', '-'], lines.join('\n') + '\n')
      const fingerprints = prints.stdout.split(/\r?\n/).filter(Boolean)
      if (prints.status !== 0 || fingerprints.length === 0) return stop({ kind: 'failed', message: sshMessage("Couldn't read the host key of {name}.", { name: profile.host }) })
      this.pendingKeys.set(id, lines)
      return stop({ kind: 'confirmHostKey', name, fingerprints })
    }

    show({ kind: 'connecting', step: 'Signing in…' })
    const shell = await this.shells.of(profile, token, kex)
    if (token.cancelled) return idle
    const result = await run(SSH, infoArguments(profile, home, kex, identity.dataFolder, dataDir, shell))
    if (token.cancelled) return idle
    const cantConnect = () => unreachable(sshMessage("SSH couldn't connect to {name}.", { name: profile.host }, lastLine(result.stderr)))
    if (result.status === 255) {
      if (authRefused(result.stderr)) return stop({ kind: 'failed', message: signInRefused(profile) })
      // Windows reads only the one key the host presents, which needn't be the pinned key's type.
      if (!usesProxy(resolved) && process.platform !== 'win32') {
        const scan = await run(KEYSCAN, keyscanArguments(resolved))
        const current = hostKeys(scan.stdout)
        // Only plain host keys can be compared: a `@cert-authority` key is never what keyscan returns.
        const pinned = await this.recordedKeys(name, false)
        if (current.size > 0 && pinned.size > 0 && ![...current].some((k) => pinned.has(k))) {
          return stop({ kind: 'failed', message: sshMessage("The host key of {name} changed. This can mean someone is intercepting the connection. Codync won't connect until the old key is removed from known_hosts.", { name: profile.host }) })
        }
      }
      return cantConnect()
    }
    const reply = readInfo(result.status, result.stdout, !!profile.computerId)
    switch (reply.kind) {
      case 'unreachable':
        return cantConnect()
      case 'hostMissing':
        // The computer's default shell may have changed since the probe: ask again on the next attempt.
        this.shells.forget(id)
        // A stopped or missing container can come back; the stock host installer outside it never is the fix.
        if (shell === 'posix' && profile.hostCommandPrefix) {
          return { kind: 'retry', message: sshMessage("The container command on {name} doesn't answer as codync-host. Is the container running?", { name: profile.host }, lastLine(result.stderr)), problem: 'container_missing' }
        }
        return { kind: 'retry', message: sshMessage("codync-host on {name} isn't answering. If it was removed, run `codync-host install` there.", { name: profile.host }, lastLine(result.stderr)), problem: 'host_missing' }
      case 'notInstalled':
        return stop({ kind: 'notInstalled', shell })
      case 'noIdentity':
        this.shells.forget(id)
        // Container runtimes use their own nonzero status for a missing container or daemon; that is
        // not evidence that the outer computer needs the stock host installer.
        if (shell === 'posix' && profile.hostCommandPrefix) return { kind: 'stop', status: { kind: 'notInstalled', shell }, problem: 'container_missing' }
        return stop({ kind: 'failed', message: sshMessage("codync-host on {name} couldn't report its identity. Run `codync-host install` there.", { name: profile.host }, lastLine(result.stderr)) })
    }
    const info = reply.info
    if (!consistent(info.computerId, info.signKey)) return stop({ kind: 'failed', message: sshMessage('{name} reported an invalid identity.', { name: profile.host }) })
    if (profile.computerId && profile.computerId !== info.computerId) {
      return stop({ kind: 'failed', message: sshMessage('{name} is now a different computer than the one saved. If it was reinstalled, remove it and add it again.', { name: profile.host }) })
    }
    if (!profile.computerId) this.remember(id, info.computerId, info.name)
    if (!info.running) return { kind: 'retry', message: sshMessage('codync-host is installed on {name} but not running. Run `codync-host install` there.', { name: info.name }), problem: 'host_missing' }

    // Tunnel: a free loopback port each attempt; a port taken in between just makes ssh exit (ExitOnForwardFailure).
    const usesBridge = shell === 'posix' && !!profile.hostCommandPrefix
    let tunnelFailure = sshMessage("Couldn't open the tunnel to {name}.", { name: profile.host })
    for (let attempt = 0; attempt < 3; attempt++) {
      const port = await freeLocalPort()
      if (port === null) return { kind: 'retry', message: sshMessage('No free local port for the tunnel.') }
      show({ kind: 'connecting', step: 'Opening the tunnel…' })
      const tunnel = await this.startTunnel(profile, port, kex, shell)
      if (!tunnel) {
        tunnelFailure = sshMessage("Couldn't open the tunnel to {name}.", { name: profile.host })
        continue
      }
      const { child, tail } = tunnel
      const alive = () => child.exitCode === null && child.signalCode === null
      const baseURL = `http://127.0.0.1:${port}`
      let health: { computerId?: string } | null = null
      for (let i = 0; i < 60 && alive() && !token.cancelled; i++) {
        health = await healthOf(baseURL, usesBridge ? 10_000 : 1_000)
        if (health) break
        await sleep(250)
      }
      if (token.cancelled) {
        child.kill()
        return idle
      }
      if (!health) {
        const detail = await tail.lastLine()
        if (alive()) child.kill()
        tunnelFailure = sshMessage("Couldn't open the tunnel to {name}.", { name: profile.host }, detail)
        continue
      }
      if (health.computerId !== info.computerId) {
        child.kill()
        return stop({ kind: 'failed', message: sshMessage('The tunnel to {name} reached a different computer than expected.', { name: profile.host }) })
      }
      // /health is public, so the answer alone doesn't prove it came through ssh: another
      // local user could have taken the port. ssh owns a normal forward's listener; the desktop
      // itself owns a container bridge's bound listener, so no other program can answer there.
      const listens = usesBridge ? true : child.pid !== undefined ? await sshListens(child.pid, port) : false
      // Disconnected, removed or edited meanwhile: this attempt must not register its tunnel.
      if (token.cancelled) {
        child.kill()
        return idle
      }
      if (!listens || !alive()) {
        console.error(`ssh: tunnel port ${port} answered by something other than ssh`)
        child.kill()
        tunnelFailure = sshMessage("Couldn't open the tunnel to {name}. Another program answered on its local port.", { name: profile.host })
        continue
      }
      this.watch(child, id, tail)
      this.tunnels.set(id, child)
      this.connectedAt.set(id, Date.now())
      this.attachments.set(id, {
        profileId: id,
        computer: { id: info.computerId, name: info.name, signKey: info.signKey, boxKey: info.boxKey ?? null },
        baseURL,
        token: info.token,
      })
      show({ kind: 'connected', localPort: port })
      return { kind: 'attached' }
    }
    if (usesBridge && /unrecognized subcommand ['"]?bridge/.test(tunnelFailure.detail ?? '')) {
      return {
        kind: 'stop',
        status: {
          kind: 'failed',
          message: sshMessage('codync-host inside the container on {name} is too old for container access. Update it there so it has the bridge command, then connect again.', { name: profile.host }, tunnelFailure.detail),
        },
        problem: 'bridge_missing',
      }
    }
    if (authRefused(tunnelFailure.detail ?? '')) return stop({ kind: 'failed', message: signInRefused(profile) })
    return unreachable(tunnelFailure)
  }

  private async recordedKeys(name: string, certAuthorities = true) {
    const keys = new Set<string>()
    for (const file of knownHostsFiles(home, dataDir)) {
      if (!existsSync(file)) continue
      const found = await run(KEYGEN, ['-F', name, '-f', file])
      if (found.status === 0) for (const k of hostKeys(found.stdout, certAuthorities)) keys.add(k)
    }
    return keys
  }

  /** ssh's stderr is read as it arrives: left unread, the pipe fills and ssh blocks mid-write, freezing the tunnel. */
  private async startTunnel(profile: SSHProfile, localPort: number, kex: string | null, shell: RemoteShell) {
    if (shell === 'posix' && profile.hostCommandPrefix) return this.startContainerTunnel(profile, localPort, kex)
    let text = ''
    let done = false
    let child: ChildProcess
    try {
      child = spawn(SSH, tunnelArguments(profile, localPort, home, kex, dataDir), { stdio: ['ignore', 'ignore', 'pipe'], windowsHide: true })
    } catch {
      return null
    }
    child.on('error', () => {})
    child.stderr?.on('data', (d: Buffer) => (text = (text + d.toString()).slice(-4096)))
    child.stderr?.on('close', () => (done = true))
    const tail = {
      /** ssh's last line, once it exited (waits briefly for the pipe to reach its end). */
      async lastLine() {
        for (let i = 0; i < 40 && !done; i++) await sleep(25)
        return lastLine(text)
      },
    }
    return { child, tail }
  }

  /**
   * A container host's loopback API cannot be a remote end of `ssh -L` outside its namespace. The
   * desktop owns the local listener; each accepted connection is piped through one SSH exec to the
   * host binary's stdio bridge inside the container. Concurrent requests and `/events` each get an
   * independent channel, while the sentinel `-N` connection supplies the tunnel lifecycle.
   */
  private async startContainerTunnel(profile: SSHProfile, localPort: number, kex: string | null) {
    let text = ''
    let done = false
    const remember = (d: Buffer) => (text = (text + d.toString()).slice(-4096))
    const connections = new Set<ChildProcess>()
    const sockets = new Set<Socket>()
    const pending = new Set<Socket>()
    // Each accepted socket costs an SSH exec and a container process. Keep ordinary parallel API use
    // fluid, but don't let a local process turn loopback connects into unbounded remote process creation.
    const pipe = (socket: Socket): void => {
      let child: ChildProcess
      try {
        child = spawn(SSH, bridgeArguments(profile, home, kex, identity.dataFolder, dataDir), { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true })
      } catch {
        socket.destroy()
        return
      }
      if (!child.stdin || !child.stdout) {
        child.kill()
        socket.destroy()
        return
      }
      connections.add(child)
      child.on('error', () => socket.destroy())
      child.stderr?.on('data', remember)
      child.stdin.on('error', () => {})
      child.stdout.on('error', () => socket.destroy())
      child.once('close', () => {
        connections.delete(child)
        // stdout's pipe ends the socket after its queued response bytes flush; destroying it here could truncate them.
        for (const next of pending) {
          pending.delete(next)
          if (!next.destroyed) {
            pipe(next)
            break
          }
        }
      })
      socket.pipe(child.stdin)
      child.stdout.pipe(socket)
      socket.once('close', () => {
        child.stdin?.end()
        if (child.exitCode === null && child.signalCode === null && !child.killed) child.kill()
      })
    }
    const server = createServer((socket) => {
      sockets.add(socket)
      socket.once('close', () => {
        sockets.delete(socket)
        pending.delete(socket)
      })
      socket.on('error', () => {})
      if (connections.size < 16) pipe(socket)
      else if (pending.size < 64) pending.add(socket)
      else socket.destroy()
    })
    server.listen(localPort, '127.0.0.1')
    // `/health` proves nothing until this server owns the port: waiting for `listening` closes
    // the free-port race against another loopback process that could otherwise receive the token.
    const bound = await new Promise<boolean>((resolve) => {
      server.once('listening', () => resolve(true))
      server.once('error', () => resolve(false))
    })
    if (!bound) return null
    let sentinel: ChildProcess
    try {
      sentinel = spawn(SSH, sentinelArguments(profile, home, kex, dataDir), { stdio: ['ignore', 'ignore', 'pipe'], windowsHide: true })
    } catch {
      server.close()
      return null
    }
    sentinel.on('error', () => {})
    sentinel.stderr?.on('data', remember)
    sentinel.stderr?.on('close', () => (done = true))
    const tunnel = new ContainerTunnel(server, sentinel, connections, sockets)
    const tail = {
      /** The sentinel or bridge's bounded stderr, once ssh exited (waits briefly for its pipe to end). */
      // Unlike the normal tunnel this keeps the whole bounded text, not only its last line: clap's
      // "unrecognized subcommand" error for an old host spans several lines, and bridge_missing matches it.
      async lastLine() {
        for (let i = 0; i < 40 && !done; i++) await sleep(25)
        return text.trim()
      },
    }
    return { child: tunnel, tail }
  }

  /** A tunnel that drops is reopened with backoff (reset once it stayed up a minute). */
  private watch(child: TunnelProcess, id: string, tail: { lastLine(): Promise<string> }) {
    child.once('exit', () => {
      void tail.lastLine().then((detail) => {
        // Only the current tunnel: a replaced or disconnected one ends without effect.
        if (this.tunnels.get(id) !== child) return
        console.log(`ssh tunnel ended: ${detail}`)
        const since = this.connectedAt.get(id)
        if (since !== undefined && Date.now() - since >= 60_000) this.backoff.delete(id)
        this.stopTunnel(id)
        this.setStatus(id, { kind: 'retrying', message: sshMessage('The SSH connection dropped.', {}, detail) })
        this.connect(id)
      })
    })
  }

  private stopTunnel(id: string) {
    const child = this.tunnels.get(id)
    this.tunnels.delete(id)
    child?.kill()
    this.connectedAt.delete(id)
    if (this.attachments.delete(id)) this.changed()
  }

  private remember(id: string, computerId: string, name: string) {
    this.profiles = this.profiles.map((p) => (p.id === id ? { ...p, computerId, name: p.name || name } : p))
    this.persist()
    this.changed()
  }

  private persist() {
    void fs.mkdir(app.getPath('userData'), { recursive: true }).then(() => fs.writeFile(this.file, JSON.stringify(this.profiles)))
  }
}

/** SSH computers for every window: `ssh:*` handlers, `ssh:change` events, tunnels stopped on quit. */
export function registerSSH(getWindows: () => BrowserWindow[], track: (event: AnalyticsEvent) => void) {
  const ssh = new SSHComputers(join(app.getPath('userData'), 'ssh-profiles.json'), (state) => {
    for (const w of getWindows()) if (!w.isDestroyed()) w.webContents.send('ssh:change', state)
  }, track)
  ipcMain.handle('ssh:state', () => ssh.state)
  ipcMain.handle('ssh:save', (_e, profile: SSHProfile) => ssh.save(profile))
  ipcMain.on('ssh:remove', (_e, id: string) => ssh.remove(id))
  ipcMain.on('ssh:connect', (_e, id: string) => ssh.reconnect(id))
  ipcMain.on('ssh:disconnect', (_e, id: string) => ssh.disconnect(id))
  ipcMain.on('ssh:trustHostKey', (_e, id: string) => void ssh.trustHostKey(id))
  ipcMain.on('ssh:install', (_e, id: string) => void ssh.install(id))
  ipcMain.handle('ssh:chooseKey', async () => {
    const result = await dialog.showOpenDialog({ defaultPath: join(home, '.ssh'), properties: ['openFile', 'showHiddenFiles'] })
    return result.canceled ? null : (result.filePaths[0] ?? null)
  })
  // ssh children outlive the app unless stopped.
  app.on('will-quit', () => ssh.disconnectAll())
  void ssh.connectAll()
}
