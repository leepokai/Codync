#!/usr/bin/env node
// Tests what happens around the iPhone's pictures (ios.mjs): the simulator is made for the run and gone after it however
// it ends, no other is touched nor runs beside a Maestro batch, and nothing is said but what went wrong or is waited for.
// `xcrun` and `xcodebuild` are stand-ins that keep their simulators in a file, so it runs on Linux too:
//
//   node tools/ui-screenshots/ios-test.mjs
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { after, test } from 'node:test'
import { until } from '../until.mjs'

const skip = process.platform === 'win32' && 'the stand-ins are scripts'
const homes = []
after(() => homes.forEach((home) => rmSync(home, { recursive: true })))

const STAND_IN = `#!${process.execPath}
const { appendFileSync, mkdirSync, readFileSync, writeFileSync } = require('node:fs')
const args = process.argv.slice(2), home = process.env.HOME
const log = (what) => appendFileSync(home + '/log', what + '\\n')
const fail = (...lines) => { console.log(lines.join('\\n')); process.exit(65) }
`
const XCRUN = `${STAND_IN}
const file = home + '/simulators.json', all = JSON.parse(readFileSync(file, 'utf8'))
const save = (list) => writeFileSync(file, JSON.stringify(list))
const [, command, udid] = args, one = all.find((each) => each.udid === udid)
if (args[0] === '--find') console.log('/simctl')
else if (args.includes('clang')) writeFileSync(args[args.indexOf('-o') + 1], '')
else if (command === 'list') console.log(JSON.stringify({ devices: { 'iOS-27-0': all } }))
else if (command === 'create') { save([...all, { name: udid, udid: 'NEW', state: 'Shutdown' }]); console.log('NEW') }
else if (command === 'boot') { log('booted ' + udid + ' ' + Object.keys(process.env).filter((name) => name.startsWith('SIMCTL_CHILD_')).sort()); one.state = 'Booted'; save(all) }
else if (command === 'shutdown') { one.state = 'Shutdown'; save(all) }
else if (args[3] === 'launchctl' && one.state === 'Booted') args[4] === 'list' ? console.log('- 0 com.apple.mobileassetd') : log(args.slice(4).join(' '))
else if (args[3] === 'defaults' && args[5] === 'com.apple.Accessibility') {
  const key = args[6]
  if (args[4] === 'write') {
    if (process.env.FAIL !== key) one[key] = Number(args[8] === 'true')
  } else {
    if (key === 'AXSDidResetD22Preferences' && !one[key]) {
      one.reads = (one.reads || 0) + 1
      if (one.reads < 3 || process.env.FAIL === 'reset') { save(all); process.exit(1) }
      one.ReduceMotionEnabled = 0
      one[key] = 1
    }
    console.log(one[key] ?? 0)
  }
  save(all)
}
else if (command === 'delete') { log('deleted ' + udid); save(all.filter((each) => each !== one)) }
else if (one?.state !== 'Booted' && all.find((each) => each.udid === args[2])?.state !== 'Booted') fail('it does not run: ' + args.join(' '))
`
const BUILD = `${STAND_IN}
if (process.env.FAIL === 'build') fail('A.swift:1:1: warning: never mind', 'A.swift:2:1: error: no such thing')
mkdirSync('build/dd/Build/Products', { recursive: true })
writeFileSync('build/dd/Build/Products/Screenshots_iphonesimulator27.0-arm64.xctestrun', '')
`
const XCODEBUILD = `${STAND_IN}
const phone = JSON.parse(readFileSync(home + '/simulators.json', 'utf8')).find(({ udid }) => udid === 'NEW')
if (process.env.FAIL !== 'never' && (!phone.AXSDidResetD22Preferences || !phone.ReduceMotionEnabled || !phone.PrefersNonBlinkingCursorIndicator)) fail('error: accessibility not ready')
const out = process.env.TEST_RUNNER_CODYNC_SCREENSHOTS_DIR + '/light'
if (!readFileSync(args[args.indexOf('-xctestrun') + 1], 'utf8')) mkdirSync(out, { recursive: true })
writeFileSync(out + '/bots.png', '')
if (process.env.FAIL === 'screen') fail('Tap Threads', 'S.swift:9: error: threads: nothing is called Threads')
if (process.env.FAIL === 'never') {
  require('node:child_process').spawn(process.execPath, ['-e', \`
    process.on('SIGTERM', () => { log('stopped'); process.exit() })
    setTimeout(() => process.exit(1), 15000) // Bound the stand-in if its driver fails to stop the group.
    function log(text) { require('node:fs').appendFileSync(process.env.HOME + '/log', text + '\\\\n') }
    log('drawing')
  \`], { stdio: ['ignore', 'inherit', 'inherit'] })
}
`

/** Has the tool draw a checkout called `Some work`, beside a simulator of its name that a killed run left and another; `batch`: while a Maestro batch runs. */
function drawing({ suite = true, batch = false, env = {} } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'ui-screenshots-ios-test-'))
  homes.push(home)
  const write = (path, text) => {
    mkdirSync(dirname(join(home, path)), { recursive: true })
    writeFileSync(join(home, path), text, { mode: 0o755 })
  }
  write('bin/xcrun', XCRUN)
  write('bin/xcodebuild', XCODEBUILD)
  write('Some work/tools/xcodebuild.sh', BUILD)
  write('Some work/build/dd/Build/Products/Screenshots_iphonesimulator26.0-arm64.xctestrun', 'an older Xcode')
  if (suite) write('Some work/apps/ios-screenshots/Screenshots.swift', '')
  write('simulators.json', JSON.stringify([{ name: 'Codync Some-work', udid: 'WALK', state: 'Booted' }, { name: 'Codync Some-work-pictures', udid: 'OLD', state: 'Booted' }]))
  write('log', '')
  write('tmp/.keep', '')
  const take = `const { take } = await import(${JSON.stringify(join(import.meta.dirname, 'ios.mjs'))}); const running = new AbortController()
    process.on('SIGTERM', () => { process.exitCode = 143; running.abort() })
    try { await take(process.env.WORK, process.env.OUT, process.env.WORK, { signal: running.signal, resetTimeout: process.env.FAIL === 'reset' ? 100 : 60000 }) } catch (error) { if (!running.signal.aborted) throw error }`
  const lock = join(home, 'maestro.lock')
  if (batch) {
    mkdirSync(lock)
    writeFileSync(join(lock, 'pid'), String(process.pid))
  }
  const child = spawn(process.execPath, ['--input-type=module', '-e', take], { env: { PATH: `${home}/bin:/bin`, HOME: home, TMPDIR: join(home, 'tmp'), MAESTRO_LOCK_ROOT: home, WORK: join(home, 'Some work'), OUT: join(home, 'out'), ...env } })
  let said = ''
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (data) => { said += data })
  return {
    child, lock,
    said: () => said,
    log: () => readFileSync(join(home, 'log'), 'utf8').trim().split('\n').filter(Boolean),
    ended: new Promise((done) => {
      child.on('close', (status, signal) => done({
        status, signal, said,
        simulators: JSON.parse(readFileSync(join(home, 'simulators.json'), 'utf8')).map(({ udid }) => udid),
        drawn: existsSync(join(home, 'out/light/bots.png')),
        left: [...readdirSync(join(home, 'tmp')).filter((name) => name !== '.keep'), ...(existsSync(lock) ? ['the lock'] : [])],
      }))
    }),
  }
}

test('a run draws in a simulator of its own, with steady glass and no downloads, and leaves none', { skip }, async () => {
  const run = drawing()
  assert.deepEqual(await run.ended, { status: 0, signal: null, said: '', simulators: ['WALK'], drawn: true, left: [] })
  assert.deepEqual(run.log(), [
    'deleted OLD',
    'booted NEW SIMCTL_CHILD_CA_DISABLE_GENERIC_SHADERS,SIMCTL_CHILD_CA_DISABLE_SDF_CACHE,SIMCTL_CHILD_CA_DISABLE_SDF_INTERFRAME_CACHE',
    'disable user/foreground/com.apple.mobileassetd', 'bootout user/foreground/com.apple.mobileassetd',
    'deleted NEW',
  ])
})

test('a checkout without the suite is left alone', { skip }, async () => {
  const run = drawing({ suite: false })
  assert.deepEqual(await run.ended, { status: 0, signal: null, said: '', simulators: ['WALK', 'OLD'], drawn: false, left: [] })
})

test('a build that fails says why, and touches no simulator', { skip }, async () => {
  const run = drawing({ batch: true, env: { FAIL: 'build' } })
  const { said, ...rest } = await run.ended
  assert.deepEqual(rest, { status: 1, signal: null, simulators: ['WALK', 'OLD'], drawn: false, left: ['the lock'] })
  assert.match(said, /^A\.swift:2:1: error: no such thing$/m)
  assert.doesNotMatch(said, /never mind/)
})

test('a screen that fails says why, keeps what was drawn and leaves no simulator', { skip }, async () => {
  const { said, ...rest } = await drawing({ env: { FAIL: 'screen' } }).ended
  assert.deepEqual(rest, { status: 1, signal: null, simulators: ['WALK'], drawn: true, left: [] })
  assert.match(said, /^S\.swift:9: error: threads: nothing is called Threads$/m)
  assert.doesNotMatch(said, /Tap Threads/)
})

test('a run that is stopped leaves no simulator either', { skip }, async () => {
  const run = drawing({ env: { FAIL: 'never' } })
  await until(() => run.log().includes('drawing'), { timeout: 60_000 })
  assert.ok(existsSync(run.lock), 'no other run drives a phone meanwhile')
  run.child.kill('SIGTERM')
  const { said: _, ...rest } = await run.ended
  assert.deepEqual(rest, { status: 143, signal: null, simulators: ['WALK'], drawn: true, left: [] })
  assert.deepEqual(run.log().slice(-2), ['stopped', 'deleted NEW'])
})

test('a run waits for the Maestro batch that is going on, and says so', { skip }, async () => {
  const run = drawing({ batch: true })
  await until(() => run.said().includes('wait for it'), { timeout: 60_000 })
  assert.deepEqual(run.log(), [], 'no simulator yet')
  rmSync(run.lock, { recursive: true })
  const { said, ...rest } = await run.ended
  assert.deepEqual(rest, { status: 0, signal: null, simulators: ['WALK'], drawn: true, left: [] })
  assert.equal(said.trim().split('\n').length, 1)
})

test('a run that is stopped while it waits leaves the batch alone', { skip }, async () => {
  const run = drawing({ batch: true })
  await until(() => run.said().includes('wait for it'), { timeout: 60_000 })
  run.child.kill('SIGTERM')
  const { said: _, ...rest } = await run.ended
  assert.deepEqual(rest, { status: 143, signal: null, simulators: ['WALK', 'OLD'], drawn: false, left: ['the lock'] })
})

for (const key of ['AXSDidResetD22Preferences', 'ReduceMotionEnabled', 'PrefersNonBlinkingCursorIndicator']) {
  test(`a missing ${key} stops drawing and releases the simulator`, { skip }, async () => {
    const { said, ...rest } = await drawing({ env: { FAIL: key.startsWith('AXS') ? 'reset' : key } }).ended
    assert.deepEqual(rest, { status: 1, signal: null, simulators: ['WALK'], drawn: false, left: [] })
    assert.ok(said.includes(key), said)
  })
}
