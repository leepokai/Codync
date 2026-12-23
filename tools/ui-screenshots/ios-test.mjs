#!/usr/bin/env node
// Tests what happens around the iPhone's pictures (ios.mjs): the simulator is made for the run and gone after it however
// it ends, no other is touched, and nothing is said but what went wrong. `xcrun` and `xcodebuild` are stand-ins that keep
// their simulators in a file, so it runs on Linux too:
//
//   node tools/ui-screenshots/ios-test.mjs
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { after, test } from 'node:test'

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
else if (command === 'delete') { log('deleted ' + udid); save(all.filter((each) => each !== one)) }
else if (one?.state !== 'Booted' && all.find((each) => each.udid === args[2])?.state !== 'Booted') fail('it does not run: ' + args.join(' '))
`
const BUILD = `${STAND_IN}
if (process.env.FAIL === 'build') fail('A.swift:1:1: warning: never mind', 'A.swift:2:1: error: no such thing')
mkdirSync('build/dd/Build/Products', { recursive: true })
writeFileSync('build/dd/Build/Products/Screenshots_iphonesimulator27.0-arm64.xctestrun', '')
`
const XCODEBUILD = `${STAND_IN}
const out = process.env.TEST_RUNNER_CODYNC_SCREENSHOTS_DIR + '/light'
if (!readFileSync(args[args.indexOf('-xctestrun') + 1], 'utf8')) mkdirSync(out, { recursive: true })
writeFileSync(out + '/bots.png', '')
if (process.env.FAIL === 'screen') fail('Tap Threads', 'S.swift:9: error: threads: nothing is called Threads')
if (process.env.FAIL === 'never') { log('drawing'); setInterval(() => {}, 1000) }
`

/** Has the tool draw a checkout called `Some work`, beside a simulator of its name that a killed run left and another. */
function drawing({ suite = true, env = {} } = {}) {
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
  const take = `const { take } = await import(${JSON.stringify(join(import.meta.dirname, 'ios.mjs'))}); await take(process.env.WORK, process.env.OUT, process.env.WORK)`
  const child = spawn(process.execPath, ['--input-type=module', '-e', take], { env: { PATH: `${home}/bin:/bin`, HOME: home, TMPDIR: join(home, 'tmp'), WORK: join(home, 'Some work'), OUT: join(home, 'out'), ...env } })
  let said = ''
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (data) => { said += data })
  return {
    child,
    log: () => readFileSync(join(home, 'log'), 'utf8').trim().split('\n').filter(Boolean),
    ended: new Promise((done) => {
      child.on('close', (status, signal) => done({
        status, signal, said,
        simulators: JSON.parse(readFileSync(join(home, 'simulators.json'), 'utf8')).map(({ udid }) => udid),
        drawn: existsSync(join(home, 'out/light/bots.png')),
        left: readdirSync(join(home, 'tmp')).filter((name) => name !== '.keep'),
      }))
    }),
  }
}

test('a run draws in a simulator of its own, with steady glass and no downloads, and leaves none', { skip }, async () => {
  const run = drawing()
  assert.deepEqual(await run.ended, { status: 0, signal: null, said: '', simulators: ['WALK'], drawn: true, left: [] })
  assert.deepEqual(run.log(), [
    'deleted OLD',
    'booted NEW SIMCTL_CHILD_CA_DISABLE_SDF_CACHE,SIMCTL_CHILD_CA_DISABLE_SDF_INTERFRAME_CACHE',
    'disable user/foreground/com.apple.mobileassetd', 'bootout user/foreground/com.apple.mobileassetd',
    'deleted NEW',
  ])
})

test('a checkout without the suite is left alone', { skip }, async () => {
  const run = drawing({ suite: false })
  assert.deepEqual(await run.ended, { status: 0, signal: null, said: '', simulators: ['WALK', 'OLD'], drawn: false, left: [] })
})

for (const [FAIL, drawn, line] of [['build', false, /^A\.swift:2:1: error: no such thing$/m], ['screen', true, /^S\.swift:9: error: threads: nothing is called Threads$/m]]) {
  test(`a ${FAIL} that fails says why, keeps what was drawn and leaves no simulator`, { skip }, async () => {
    const run = drawing({ env: { FAIL } })
    const { said, ...rest } = await run.ended
    assert.deepEqual(rest, { status: 1, signal: null, simulators: ['WALK'], drawn, left: [] })
    assert.match(said, line)
    assert.doesNotMatch(said, /never mind|Tap Threads/)
    assert.equal(run.log().some((line) => line.startsWith('booted')), drawn, 'boots only once there is an app')
  })
}

test('a run that is stopped leaves no simulator either', { skip }, async () => {
  const run = drawing({ env: { FAIL: 'never' } })
  const drawingNow = setInterval(() => { if (run.log().includes('drawing')) run.child.kill('SIGTERM') }, 50)
  const { said: _, ...rest } = await run.ended
  clearInterval(drawingNow)
  assert.deepEqual(rest, { status: null, signal: 'SIGTERM', simulators: ['WALK'], drawn: true, left: [] })
})
