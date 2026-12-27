import { spawn, type ChildProcess } from 'node:child_process'
import { existsSync, promises as fs } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, win32 } from 'node:path'
import type { SSHKexGap } from '../shared/analytics.ts'
import type { SSHProfile } from '../shared/ssh.ts'
import { keyscanArguments, orphanTunnelPattern, ownsWindowsTunnel, pqKexAlgorithms, presentedKeyArguments, resolveArguments, type WindowsProcess } from './ssh-command.ts'
import { parseConfig, type Resolved } from './ssh-parse.ts'

const systemRoot = process.env.SystemRoot ?? 'C:\\Windows'

export function sshTools(os = process.platform, root = systemRoot) {
  const directory = os === 'win32' ? win32.join(root, 'System32', 'OpenSSH') : '/usr/bin'
  const tool = (name: string) => os === 'win32' ? win32.join(directory, `${name}.exe`) : `${directory}/${name}`
  return { ssh: tool('ssh'), keygen: tool('ssh-keygen'), keyscan: tool('ssh-keyscan') }
}

const tools = sshTools()
export const SSH = tools.ssh
export const KEYGEN = tools.keygen
export const KEYSCAN = tools.keyscan
const POWERSHELL = win32.join(systemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
const LSOF = ['/usr/sbin/lsof', '/usr/bin/lsof'].find((p) => existsSync(p)) ?? null

/** How to install the OpenSSH tools when one is missing, or null. */
export function missingTools(): string | null {
  if ([SSH, KEYGEN, KEYSCAN].every((tool) => existsSync(tool))) return null
  return process.platform === 'win32' ? 'Install OpenSSH Client in Windows Settings → Optional features, then connect again.' : 'Install OpenSSH, then connect again.'
}

/** What `ssh -Q kex` printed, null when it failed. */
let supportedKex: Promise<string | null> | undefined

/**
 * The `KexAlgorithms` every sign-in to a host uses (`pqKexAlgorithms`), from what `ssh -G` resolved for it; `gap` hears
 * why there are none. This computer's ssh says which it has once per run of the app, and is asked again if it didn't answer.
 */
export async function signInKex(resolved: Resolved | null, gap: (reason: SSHKexGap) => void, ask = () => run(SSH, ['-Q', 'kex'])) {
  supportedKex ??= ask().then((r) => r.status === 0 ? r.stdout : null)
  const supported = await supportedKex
  if (supported === null) supportedKex = undefined
  const kex = pqKexAlgorithms(supported ?? '', resolved?.kexAlgorithms ?? null)
  if (kex === null) gap(supported === null ? 'unanswered' : 'unsupported')
  return kex
}

/** What `ssh -G` resolves the profile to, or null when it can't. */
export async function resolveConfig(profile: SSHProfile) {
  const config = await run(SSH, resolveArguments(profile))
  return config.status === 0 ? parseConfig(config.stdout) : null
}

/** The last thing the tool said, for showing next to an error. */
export const lastLine = (text: string) => text.split(/\r?\n/).filter(Boolean).pop() ?? ''

interface Result { status: number; stdout: string; stderr: string }

/** Runs a tool with hidden Windows consoles while draining both output pipes; one that hangs is killed after `timeout` ms. */
export function run(bin: string, args: string[], input?: string, timeout = 30_000): Promise<Result> {
  return new Promise((resolve) => {
    let stdout = ''
    let stderr = ''
    let child: ChildProcess
    try {
      child = spawn(bin, args, { stdio: [input === undefined ? 'ignore' : 'pipe', 'pipe', 'pipe'], windowsHide: true, timeout })
    } catch (error) {
      return resolve({ status: -1, stdout, stderr: String(error) })
    }
    child.stdout?.on('data', (d: Buffer) => (stdout += d.toString()))
    child.stderr?.on('data', (d: Buffer) => (stderr += d.toString()))
    child.once('error', (error) => { resolve({ status: -1, stdout, stderr: error.message }) })
    child.once('close', (code) => { resolve({ status: code ?? -1, stdout, stderr }) })
    child.stdin?.on('error', () => { /* A tool can exit before consuming its input. */ })
    if (input !== undefined) child.stdin?.end(input)
  })
}

/**
 * The host's keys in known_hosts form, read before any sign-in. Windows' ssh-keyscan (OpenSSH 9.5) offers a key exchange
 * it can't run and reads nothing from current servers, so there ssh records the one key the host presents instead.
 */
export async function scanHostKeys(r: Resolved): Promise<string> {
  if (process.platform !== 'win32') return (await run(KEYSCAN, keyscanArguments(r))).stdout
  const dir = await fs.mkdtemp(join(tmpdir(), 'codync-ssh-')).catch(() => null)
  if (dir === null) return ''
  const file = join(dir, 'known_hosts')
  await run(SSH, presentedKeyArguments(r, file))
  const text = await fs.readFile(file, 'utf8').catch(() => '')
  // eslint-disable-next-line no-restricted-syntax -- a scratch folder left in temp is harmless
  await fs.rm(dir, { recursive: true, force: true }).catch(() => {})
  return text
}

/**
 * The script goes in as plain text: antivirus software can take an app that starts PowerShell with an encoded command
 * for malware and remove it (#264). Its strings are in single quotes, which reach PowerShell as they are.
 */
const powershellArguments = (script: string) => ['-NoProfile', '-NonInteractive', '-Command', script]

export function listenerCommand(pid: number, port: number) {
  if (!Number.isSafeInteger(pid) || pid <= 0 || !Number.isInteger(port) || port < 1 || port > 65535) throw new Error('Invalid listener')
  // Some Windows builds misreport listening sockets' State. Verify the owner of
  // an actual loopback connection using its exact reverse tuple instead.
  return `$ErrorActionPreference='Stop'
$client = [System.Net.Sockets.TcpClient]::new()
try {
  $client.Connect('127.0.0.1', ${port})
  $peer = $client.Client.LocalEndPoint.Port
  Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort ${port} -RemoteAddress 127.0.0.1 -RemotePort $peer -ErrorAction Stop |
    Where-Object { $_.OwningProcess -eq ${pid} } | ForEach-Object { $_.OwningProcess }
} finally { $client.Dispose() }`
}

/** Never send the host token until the listener is owned by the exact ssh child. */
export async function sshListens(pid: number, port: number): Promise<boolean> {
  if (process.platform === 'win32') {
    const found = await run(POWERSHELL, powershellArguments(listenerCommand(pid, port)))
    return found.status === 0 && found.stdout.split(/\r?\n/).some((line) => line.trim() === String(pid))
  }
  if (LSOF) {
    const found = await run(LSOF, ['-a', '-n', '-P', '-p', String(pid), `-iTCP@127.0.0.1:${port}`, '-sTCP:LISTEN', '-t'])
    return found.status === 0 && found.stdout.split(/\r?\n/).includes(String(pid))
  }
  if (process.platform !== 'linux') return false
  try {
    const local = `0100007F:${port.toString(16).toUpperCase().padStart(4, '0')}`
    const tcp = await fs.readFile('/proc/net/tcp', 'utf8')
    const inodes = tcp.split('\n').map((line) => line.trim().split(/\s+/))
      .filter((f) => f[1] === local && f[3] === '0A').map((f) => `socket:[${f[9]}]`)
    if (inodes.length === 0) return false
    const descriptors = await fs.readdir(`/proc/${pid}/fd`)
    for (const fd of descriptors) {
      const link = await fs.readlink(`/proc/${pid}/fd/${fd}`).catch(() => '')
      if (inodes.includes(link)) return true
    }
  // eslint-disable-next-line no-restricted-syntax -- a process can exit while its sockets are inspected
  } catch {}
  return false
}

const sshProcesses = `$ErrorActionPreference='Stop'; $p = @(Get-CimInstance Win32_Process -Filter 'Name=''ssh.exe''' | Select-Object ProcessId, ExecutablePath, CommandLine); ConvertTo-Json -InputObject $p -Compress -Depth 2`

/**
 * Tunnels a crashed or force-quit copy of this app left running: only they carry `dir`'s known_hosts file. Without an
 * SSH computer (`profiles` is 0) there are none, and nothing is started to look for them.
 */
export async function killOrphanTunnels(dir: string, profiles: number, os = process.platform, runTool = run) {
  if (profiles === 0) return
  if (os !== 'win32') {
    await runTool('/usr/bin/pkill', ['-f', '--', orphanTunnelPattern(SSH, dir)])
    return
  }
  const result = await runTool(POWERSHELL, powershellArguments(sshProcesses))
  if (result.status !== 0) { console.error('ssh: could not inspect leftover tunnels'); return }
  try {
    for (const candidate of JSON.parse(result.stdout) as WindowsProcess[]) {
      if (!ownsWindowsTunnel(candidate, SSH, dir)) continue
      // eslint-disable-next-line no-restricted-syntax -- it already exited
      try { process.kill(candidate.ProcessId) } catch {}
    }
  } catch (error) { console.error('ssh: could not inspect leftover tunnels', error) }
}
