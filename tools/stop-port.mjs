#!/usr/bin/env node
// Stops what listens on a port, by PID, never by a command-line pattern: `pkill -f "serve --port N"` also matches the
// shell that runs it, and once hung an agent for hours. Never stops this process or its parents.
//   node tools/stop-port.mjs <port> [<port>…]   the processes listening on each port
//   node tools/stop-port.mjs --sandbox [--dir <worktree>] [--name <name>]
//                                               this worktree's `npm run dev` sandbox: its host (whose exit stops the
//                                               app and local cloud with it) and the matching Android emulator
// Exits 0 once every port is free, 1 when one is still taken after SIGKILL.
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { avdName, isWorktreeAvd, stopAvd } from './android-emulator.mjs'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const run = (cmd, args) => {
  try {
    return execFileSync(cmd, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], timeout: 10_000 })
  } catch (e) {
    return e.stdout ?? ''
  }
}

/** PIDs listening on a TCP port: lsof (macOS, most Linux), else ss. */
export const listeners = (port) => {
  if (process.platform === 'win32') {
    const rows = run('netstat', ['-ano', '-p', 'tcp']).split('\n').map((line) => line.trim().split(/\s+/))
    return [...new Set(rows.filter(([, local, , state]) => local?.endsWith(`:${port}`) && state === 'LISTENING').map((row) => Number(row[4])).filter(Boolean))]
  }
  const lsof = run('lsof', ['-nP', '-t', `-iTCP:${port}`, '-sTCP:LISTEN'])
  const pids = lsof.split('\n').map(Number).filter(Boolean)
  if (pids.length || process.platform === 'darwin') return [...new Set(pids)]
  return [...new Set([...run('ss', ['-Hltnp', `sport = :${port}`]).matchAll(/pid=(\d+)/g)].map((m) => Number(m[1])))]
}

/** This process and its parents: never ours to stop. */
const ownTree = () => {
  const own = new Set([process.pid])
  let pid = process.ppid
  while (pid > 1 && !own.has(pid)) {
    own.add(pid)
    pid = Number(run('ps', ['-o', 'ppid=', '-p', String(pid)]).trim()) || 0
  }
  return own
}

const signal = (pids, sig) => {
  for (const pid of pids) {
    try {
      process.kill(pid, sig)
    } catch {
      // Already gone.
    }
  }
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

export const stopPort = async (port, log = console.log, expectedPid) => {
  const own = ownTree()
  const pids = () => listeners(port).filter((pid) => !own.has(pid))
  let left = pids()
  if (expectedPid !== undefined && left.some((pid) => pid !== expectedPid)) throw new Error(`Port ${port} belongs to another process.`)
  if (!left.length) return true
  log(`port ${port}: stopping ${left.join(', ')}`)
  signal(left, 'SIGTERM')
  for (let i = 0; i < 20 && left.length; i++) {
    await sleep(500)
    left = pids()
  }
  if (left.length) {
    log(`port ${port}: ${left.join(', ')} still running after 10 s, SIGKILL`)
    if (expectedPid !== undefined && left.some((pid) => pid !== expectedPid)) return false
    signal(left, 'SIGKILL')
    await sleep(1000)
    left = pids()
  }
  if (left.length) log(`port ${port}: still taken by ${left.join(', ')}`)
  return left.length === 0
}

const prefix = '.codync-dev-'

// A killed supervisor cannot close Electron. On Unix dev.mjs gives electron-vite and its
// children a dedicated process group. Check that group before signalling a DevTools listener.
export async function stopDevTools(port, appGroup) {
  for (const pid of listeners(port)) {
    const group = Number(run('ps', ['-o', 'pgid=', '-p', String(pid)]).trim())
    if (!group || group !== appGroup) {
      if (!listeners(port).includes(pid)) continue
      throw new Error(`DevTools port ${port} belongs to another process group.`)
    }
    if (!await stopPort(port, console.log, pid)) throw new Error(`Could not stop DevTools on ${port}.`)
  }
}

/** Prefer the worktree default. Never guess between multiple named sandboxes. */
export function sandboxOf(worktree, name, home = homedir()) {
  const matches = []
  for (const folder of readdirSync(home)) {
    if (!folder.startsWith(prefix) || (name !== undefined && folder !== prefix + name)) continue
    const file = join(home, folder, 'sandbox.json')
    if (!existsSync(file)) continue
    const record = JSON.parse(readFileSync(file, 'utf8'))
    if (resolve(record.worktree) === worktree) matches.push({ ...record, name: folder.slice(prefix.length) })
  }
  if (matches.length < 2) return matches[0]
  const standard = basename(worktree).replace(/[^A-Za-z0-9._-]+/g, '-')
  const found = matches.find((box) => box.name === standard)
  if (!found) throw new Error('Several sandboxes belong to this worktree. Specify --name <name>.')
  return found
}

async function stopSandbox(args) {
  const i = args.indexOf('--dir')
  const dir = resolve(i >= 0 ? args[i + 1] : run('git', ['rev-parse', '--show-toplevel']).trim() || process.cwd())
  const n = args.indexOf('--name')
  if (n >= 0 && !args[n + 1]) throw new Error('Missing sandbox name.')
  const box = sandboxOf(dir, n >= 0 ? args[n + 1] : undefined)
  if (!box) return console.log('No matching sandbox in this worktree.')
  const { port, name, hostPid } = box
  if (!Number.isInteger(port) || port < 19300 || port > 19399) throw new Error('Invalid sandbox port.')
  // The host exit stops Electron and its cloud. Never signal a new listener on a stale sandbox port.
  if (!await stopPort(port, console.log, hostPid ?? null)) throw new Error(`Could not stop ${name}.`)
  const avd = avdName(name)
  if (isWorktreeAvd(avd) && await stopAvd(avd)) console.log(`Stopped Android emulator ${avd}`)
  if (box.appGroup) await stopDevTools(port + 10000, box.appGroup)
}

const main = async () => {
  const args = process.argv.slice(2)
  if (args.includes('--sandbox')) return stopSandbox(args)
  const ports = args.map(Number)
  if (!ports.length || ports.some((p) => !Number.isInteger(p) || p <= 0)) {
    console.error('Usage: node tools/stop-port.mjs <port> [<port>…] | --sandbox [--dir <worktree>] [--name <name>]')
    process.exit(2)
  }
  let ok = true
  for (const port of ports) ok = (await stopPort(port)) && ok
  process.exitCode = ok ? 0 : 1
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main()
