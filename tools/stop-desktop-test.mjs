// stop-desktop.sh on apps made for the test, never an installed one: `node tools/stop-desktop-test.mjs`.
// Only macOS itself pauses an app, so an app that ignores the request to quit stands in for a paused one, and a stand-in
// for python3 answers for the kernel's flag.
import assert from 'node:assert/strict'
import { execFile, execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import { promisify } from 'node:util'

const isMac = process.platform === 'darwin'
const script = readFileSync(join(import.meta.dirname, 'stop-desktop.sh'), 'utf8')
// On Linux these answer for macOS: ps reads a program's path from /proc, where Linux's own gives its name, and python3
// says that the app isn't paused.
const ON_LINUX = {
  ps: `path() { readlink "/proc/$1/exe" 2>/dev/null; }
if [ "$2" = -p ]; then path "$3"; exit; fi
for dir in /proc/[0-9]*; do echo "\${dir#/proc/} $(path "\${dir#/proc/}")"; done`,
  python3: 'exit 1',
}
// What an app does, in Bash. Each says when it runs, and ends well (exit code 0) once its input does.
const QUITS = 'echo runs; read -r _; exit 0'
const NEVER_QUITS = `trap '' TERM; ${QUITS}`
// The ten seconds an app that never quits is given are over at once.
const NO_WAIT = { sleep: 'exit 0' }

function testFolder(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'codync-stop-')))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

/** Runs `code` as `<parent>/Codync Dev.app`, whose executable is a copy of Bash. `closed`: its exit code and signal. */
async function startApp(t, parent, code) {
  const bundle = join(parent, 'Codync Dev.app')
  const executable = join(bundle, 'Contents/MacOS/Codync Dev')
  mkdirSync(dirname(executable), { recursive: true })
  copyFileSync('/bin/bash', executable)
  if (isMac) execFileSync('codesign', ['--force', '--sign', '-', executable], { stdio: 'pipe' })
  const child = spawn(executable, ['-c', code], { cwd: parent })
  t.after(() => child.kill('SIGKILL'))
  const closed = once(child, 'close')
  await once(child.stdout, 'data')
  return { bundle, child, closed }
}

/** Runs the script from stdin, as the Mac mini's install does, with `standIns` for the commands it calls. */
async function stop({ bundle }, standIns = {}) {
  const parent = dirname(bundle)
  const bin = join(parent, 'bin')
  mkdirSync(bin, { recursive: true })
  for (const [command, body] of Object.entries(isMac ? standIns : { ...ON_LINUX, ...standIns })) {
    writeFileSync(join(bin, command), `#!/bin/sh\n${body}\n`, { mode: 0o755 })
  }
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}` }
  const run = promisify(execFile)('bash', ['-s', '--', bundle], { cwd: parent, env, timeout: 60_000 })
  run.child.stdin.end(isMac ? script : script.replaceAll('/bin/ps', 'ps'))
  const { code = 0, stdout, stderr } = await run.catch((error) => error)
  return { status: code, stdout, stderr }
}

const STOPPED = { status: 0, stdout: '', stderr: '' }

test('an app that quits when asked is stopped, and the same app in another bundle keeps running', async (t) => {
  const dir = testFolder(t)
  const app = await startApp(t, join(dir, 'desktop'), QUITS)
  const other = await startApp(t, join(dir, 'other'), QUITS)
  assert.deepEqual(await stop(app), STOPPED)
  assert.deepEqual(await app.closed, [null, 'SIGTERM'])
  assert.deepEqual(await stop(app), STOPPED, 'an absent app is fine')
  other.child.stdin.end()
  assert.deepEqual(await other.closed, [0, null])
})

test('an app macOS paused is force-closed, and the output says why', async (t) => {
  const app = await startApp(t, testFolder(t), NEVER_QUITS)
  const { status, stdout } = await stop(app, { python3: 'exit 0', ...NO_WAIT })
  assert.equal(status, 0)
  assert.match(stdout, new RegExp(`^macOS had paused ${app.bundle}/.* \\(PID ${app.child.pid}\\) .*force-closed it$`, 'm'))
  assert.deepEqual(await app.closed, [null, 'SIGKILL'])
})

test('an app that is only slow to quit is never force-closed', async (t) => {
  const app = await startApp(t, testFolder(t), NEVER_QUITS)
  // On a Mac its own kernel answers, about an app that isn't paused.
  const { status, stdout, stderr } = await stop(app, NO_WAIT)
  assert.deepEqual([status, stdout], [1, ''])
  assert.match(stderr, new RegExp(`^Timed out stopping ${app.bundle}/.* \\(PID ${app.child.pid}\\)$`, 'm'))
  app.child.stdin.end()
  assert.deepEqual(await app.closed, [0, null])
})

test('a PID that is another program by the time of the force close is left alone', async (t) => {
  const dir = testFolder(t)
  execFileSync('mkfifo', ['check', 'changed'], { cwd: dir })
  // The check for a pause has the app become `cat`, under the same PID.
  const app = await startApp(t, dir, `trap '' TERM; echo runs; read -r _ <check; exec sh -c 'echo >changed; exec cat'`)
  assert.deepEqual(await stop(app, { python3: 'echo >check; read -r _ <changed', ...NO_WAIT }), STOPPED)
  app.child.stdin.end()
  assert.deepEqual(await app.closed, [0, null])
})
