// Self-check for tools/stop-port.mjs against a throwaway server: node tools/stop-port-test.mjs
import { spawn, spawnSync } from 'node:child_process'
import { createServer } from 'node:net'
import { fileURLToPath } from 'node:url'
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { listeners, sandboxOf, stopDevTools, stopPort } from './stop-port.mjs'

const freePort = () => new Promise((done) => {
  const s = createServer().listen(0, '127.0.0.1', () => {
    const { port } = s.address()
    s.close(() => done(port))
  })
})
const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const home = mkdtempSync(join(tmpdir(), 'sandbox-selection-'))
try {
  const worktree = join(home, 'default')
  const record = (name, owner = worktree) => {
    const dir = join(home, '.codync-dev-' + name)
    mkdirSync(dir)
    writeFileSync(join(dir, 'sandbox.json'), JSON.stringify({ worktree: owner }))
  }
  record('a')
  record('b')
  record('other', home)
  assert.equal(sandboxOf(worktree, 'b', home).name, 'b')
  assert.equal(sandboxOf(worktree, 'other', home), undefined)
  assert.equal(sandboxOf(worktree, 'missing', home), undefined)
  assert.throws(() => sandboxOf(worktree, undefined, home), /Specify --name/)
  record('default')
  assert.equal(sandboxOf(worktree, undefined, home).name, 'default')
} finally {
  rmSync(home, { recursive: true })
}

const port = await freePort()
// A server whose command line holds the port, as `serve --port N` does.
const server = spawn(process.execPath, ['-e', `require('net').createServer().listen(${port}, '127.0.0.1')`, '--', 'serve', '--port', String(port)], { stdio: 'ignore' })
for (let i = 0; i < 40 && !listeners(port).length; i++) await sleep(100)
check(listeners(port).includes(server.pid), `the server listens on ${port}`)

await assert.rejects(stopPort(port, console.log, process.pid), /another process/)
check(listeners(port).includes(server.pid), 'a reused sandbox port keeps its new listener')

if (process.platform !== 'win32') {
  await assert.rejects(stopDevTools(port, -1), /another process group/)
  const cdp = await freePort()
  const orphan = spawn(process.execPath, ['-e', `require('net').createServer().listen(${cdp}, '127.0.0.1')`], { detached: true, stdio: 'ignore' })
  try {
    for (let i = 0; i < 40 && !listeners(cdp).length; i++) await sleep(100)
    assert.ok(listeners(cdp).includes(orphan.pid))
    await stopDevTools(cdp, orphan.pid)
    assert.equal(listeners(cdp).length, 0)
  } finally {
    orphan.kill()
  }
}

const script = fileURLToPath(new URL('./stop-port.mjs', import.meta.url))
const r = spawnSync(process.execPath, [script, String(port)], { encoding: 'utf8', timeout: 30_000 })
check(r.status === 0, `stop-port exits 0: ${r.status} ${r.stdout}${r.stderr}`)
check(listeners(port).length === 0, 'the port is free')
for (let i = 0; i < 20 && server.exitCode === null && server.signalCode === null; i++) await sleep(100)
check(server.signalCode === 'SIGTERM', `the server stopped on SIGTERM: ${server.signalCode}`)

const idle = spawnSync(process.execPath, [script, String(port)], { encoding: 'utf8', timeout: 30_000 })
check(idle.status === 0, 'a free port is already stopped')
const bad = spawnSync(process.execPath, [script, 'x'], { encoding: 'utf8', timeout: 30_000 })
check(bad.status === 2, 'a bad port is a usage error')

server.kill()
if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('stop-port: all checks passed')
