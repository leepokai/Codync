#!/usr/bin/env node
// Stops what listens on a port, by PID, never by a command-line pattern: `pkill -f "serve --port N"` also matches the
// shell that runs it, and once hung an agent for hours. Never stops this process or its parents.
//   node tools/stop-port.mjs <port> [<port>…]   the processes listening on each port
//   node tools/stop-port.mjs --sandbox [--dir <worktree>]
//                                               this worktree's `npm run dev` sandbox: its host (whose exit stops the
//                                               app and local cloud with it) and its app's DevTools port
// Exits 0 once every port is free, 1 when one is still taken after SIGKILL.
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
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

export const stopPort = async (port, log = console.log) => {
  const own = ownTree()
  const pids = () => listeners(port).filter((pid) => !own.has(pid))
  let left = pids()
  if (!left.length) return true
  log(`port ${port}: stopping ${left.join(', ')}`)
  signal(left, 'SIGTERM')
  for (let i = 0; i < 20 && left.length; i++) {
    await sleep(500)
    left = pids()
  }
  if (left.length) {
    log(`port ${port}: ${left.join(', ')} still running after 10 s, SIGKILL`)
    signal(left, 'SIGKILL')
    await sleep(1000)
    left = pids()
  }
  if (left.length) log(`port ${port}: still taken by ${left.join(', ')}`)
  return left.length === 0
}

/** The ports of the sandbox `npm run dev` runs for `worktree` (apps/desktop/tools/dev.mjs writes sandbox.json). */
const portsOfSandbox = (worktree) => {
  for (const folder of readdirSync(homedir()).filter((f) => f.startsWith('.codync-dev-'))) {
    const file = join(homedir(), folder, 'sandbox.json')
    if (!existsSync(file)) continue
    const record = JSON.parse(readFileSync(file, 'utf8'))
    if (resolve(record.worktree) === worktree) return [record.port, record.port + 10000]
  }
  return null
}

const main = async () => {
  const args = process.argv.slice(2)
  let ports
  if (args.includes('--sandbox')) {
    const i = args.indexOf('--dir')
    const dir = resolve(i >= 0 ? args[i + 1] : run('git', ['rev-parse', '--show-toplevel']).trim() || process.cwd())
    ports = portsOfSandbox(dir)
    if (!ports) {
      console.log(`No sandbox belongs to ${dir}: nothing to stop.`)
      return
    }
  } else {
    ports = args.map(Number)
  }
  if (!ports.length || ports.some((p) => !Number.isInteger(p) || p <= 0)) {
    console.error('Usage: node tools/stop-port.mjs <port> [<port>…] | --sandbox [--dir <worktree>]')
    process.exit(2)
  }
  let ok = true
  for (const port of ports) ok = (await stopPort(port)) && ok
  process.exitCode = ok ? 0 : 1
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main()
