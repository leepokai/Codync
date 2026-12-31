// Checks tools/maestro-run.mjs: what it reads from Maestro's reports, and whole runs against stand-in phones and a
// stand-in Maestro (phone-stand-ins.mjs), alone and beside each other: node tools/maestro-run-test.mjs
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { chmodSync, closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { createServer as createHttpServer } from 'node:http'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { describe, test } from 'node:test'
import { DRIVER_PORT, reach, reduceMotionBack } from './maestro-phones.mjs'
import { driverLost, failedFlows, minuteLimit, needsReboot, outcomes, retryCount, setupEnv, setupNotHere, setupReady } from './maestro-run.mjs'
import { computer, root, sandbox, skip } from './phone-stand-ins.mjs'
import { until } from './until.mjs'

const junit = '<testsuite><testcase id="a" name="a"></testcase><testcase id="b" name="b"><failure>x</failure></testcase></testsuite>'

test('a mistyped number stops the run', () => {
  assert.equal(retryCount(), 0)
  assert.equal(retryCount('2'), 2)
  for (const bad of ['-1', '1.5', 'x', '']) assert.throws(() => retryCount(bad))
  assert.equal(minuteLimit(), null)
  assert.equal(minuteLimit('30'), 30)
  for (const bad of ['0', '-1', 'x', '']) assert.throws(() => minuteLimit(bad), /--minutes is/)
})

test("a setup script is ready on a whole line, which gives the run's variables", () => {
  assert.deepEqual(setupEnv('ready\n-e CHAIN_IOS=abc -e CHAIN_ANDROID=d-1\n'), { CHAIN_IOS: 'abc', CHAIN_ANDROID: 'd-1' })
  // A chunk that ends mid-line would cut the last value short.
  assert.equal(setupReady('-e CHAIN_IOS=abc -e CHAIN_AND'), false)
  assert.equal(setupReady('-e CHAIN_IOS=abc -e CHAIN_ANDROID=d-1\n'), true)
  assert.equal(setupReady('rea'), false)
  assert.equal(setupReady('ready\n'), true)
})

test("a setup script that can't set its flow up here says why, on a whole line", () => {
  assert.equal(setupNotHere('not here: the cloud is off\n'), 'the cloud is off')
  assert.equal(setupNotHere('not here: the clo'), null)
  assert.equal(setupNotHere('ready\n'), null)
})

test("the cloud assistants' setup leaves a host whose cloud isn't its stand-in as it was", async (t) => {
  let cloud
  const called = []
  const host = createHttpServer((req, res) => {
    const method = basename(req.url)
    called.push(method)
    if (method === 'setCloud') cloud = { enabled: true, url: 'https://cloud.example' }
    res.end(JSON.stringify(method === 'cloudStatus' || method === 'setCloud' ? cloud : { computerId: 'c' }))
  })
  // Below the ports a system gives out itself, so the stand-in's (+ 20000) is a real one.
  const port = 21000 + Math.floor(Math.random() * 9000)
  host.listen(port, '127.0.0.1')
  await once(host, 'listening')
  t.after(() => host.close())
  const home = mkdtempSync(join(tmpdir(), 'cloud-assistants-setup-'))
  t.after(() => rmSync(home, { recursive: true }))
  writeFileSync(join(home, 'sandbox.json'), JSON.stringify({ port }))
  // Off (its address unknown), then on another cloud.
  for (cloud of [{ enabled: false, url: null }, { enabled: true, url: 'https://cloud.example' }]) {
    const setup = spawn(process.execPath, [join(root, 'apps/maestro/cloud-assistants-setup.mjs'), String(port), 'token', home], { stdio: ['ignore', 'pipe', 'inherit'] })
    const [output, [code]] = await Promise.all([setup.stdout.toArray(), once(setup, 'exit')])
    assert.equal(code, 0)
    assert.match(setupNotHere(output.join('')), /cloud must be the stand-in/)
  }
  assert.ok(!called.includes('setCloud'), `the host was asked ${called.join(', ')}`)
})

test('the report gives each flow its outcome; a failed attempt with none failed them all', () => {
  assert.deepEqual(failedFlows(junit), ['b'])
  assert.deepEqual(outcomes(['/f/a.yaml', '/f/b.yaml'], junit, false), [{ flow: 'a.yaml', ok: true }, { flow: 'b.yaml', ok: false }])
  assert.deepEqual(outcomes(['/f/a.yaml'], null, true), [{ flow: 'a.yaml', ok: true }])
  // As Maestro 2.14.0 writes it: how long each took goes along.
  const timed = '<testsuite time="159.0"><testcase id="a" name="a" classname="a" time="37.0" status="SUCCESS"><properties/></testcase></testsuite>'
  assert.deepEqual(outcomes(['/f/a.yaml'], timed, true), [{ flow: 'a.yaml', ok: true, seconds: 37 }])
  assert.deepEqual(outcomes(['/f/a.yaml'], null, false), [{ flow: 'a.yaml', ok: false, unreported: true }])
  assert.deepEqual(outcomes(['/f/a.yaml'], '<testsuite></testsuite>', false), [{ flow: 'a.yaml', ok: false, unreported: true }])
})

test('a driver that went away asks for a fresh simulator, an ordinary failure only before a retry', () => {
  for (const said of ['Device became unreachable during tap', 'Device became unreachable while processing deviceInfo', 'iOS driver not ready in time, consider increasing timeout',
    'java.lang.IllegalStateException: An error was encountered processing the command (domain=FBSOpenApplicationServiceErrorDomain, code=1)']) {
    assert.equal(driverLost(`<failure>${said}</failure>`), true, said)
  }
  assert.equal(driverLost('<failure>Assertion is false: &quot;4 / 12&quot; is visible</failure>'), false)
  assert.equal(driverLost(null), false)
  const failed = [{ flow: 'a.yaml', ok: false }]
  // The driver can die after its last flow, which no report says.
  assert.equal(needsReboot(1, failed, '<failure>Assertion is false</failure>'), true)
  assert.equal(needsReboot(0, failed, '<failure>Assertion is false</failure>'), false)
  assert.equal(needsReboot(0, failed, '<failure>Device became unreachable during tap</failure>'), true)
})

test('Reduce Motion goes back to what it was, unset included', () => {
  assert.deepEqual(reduceMotionBack(null), ['delete', 'com.apple.Accessibility', 'ReduceMotionEnabled'])
  assert.deepEqual(reduceMotionBack('0\n'), ['write', 'com.apple.Accessibility', 'ReduceMotionEnabled', '-bool', 'false'])
  assert.equal(reduceMotionBack('1\n').at(-1), 'true')
})

/** Holds a driver's port on a lane past those of real runs on this computer, and past one another copy of this test holds. */
async function holdPort() {
  for (let lane = 10; ; lane += 1) {
    const holder = createServer().listen(DRIVER_PORT + lane, '127.0.0.1')
    if (await once(holder, 'listening').then(() => true, () => false)) return { lane, holder }
  }
}

test('a port a killed driver still holds is passed over', async () => {
  const { lane, holder } = await holdPort()
  try {
    assert.deepEqual(await reach({ kind: 'ios', id: 'udid' }, lane), ['--driver-host-port', String(DRIVER_PORT + 100 + lane)])
  } finally {
    holder.close()
  }
})

/**
 * Notes when it starts and ends and what it was given, and writes a report. Started `HELD`, it works until the test lets
 * it go (two minutes at most), so what runs side by side doesn't hang on how fast this computer is. The flows in
 * `$HOME/fails.json` (name → how the report puts it) fail once, and its driver doesn't come up as many times as
 * `$HOME/down` says. Stopped, it takes a moment to end, as Maestro does.
 */
const MAESTRO = `#!${process.execPath}
const { appendFileSync, existsSync, readFileSync, renameSync, rmSync, writeFileSync } = require('node:fs')
const args = process.argv.slice(2)
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined)
const home = process.env.MAESTRO_OPTS.match(/-Duser.home="(.*)"/)[1]
const run = { device: option('--device'), host: option('--host'), port: option('--port') ?? option('--driver-host-port'), output: option('--debug-output'), home, homeThere: existsSync(home),
  key: existsSync(home + '/.android/adbkey'), flows: args.filter((a) => a.endsWith('.yaml')).map((a) => a.split('/').at(-1).replace('.yaml', '')), hostPort: args.find((a) => a.startsWith('HOST_PORT='))?.slice(10) }
const note = (event) => appendFileSync(process.env.HOME + '/runs.jsonl', JSON.stringify({ event, at: Date.now(), ...run }) + '\\n')
// sleep-ok: the stand-in takes this long to do its work.
const later = (event, code, ms) => setTimeout(() => { note(event); process.exit(code) }, ms)
process.on('SIGTERM', () => { clearInterval(work); later('stopped', 143, 200) })
note('start')
const heldTo = process.env.HELD ? Date.now() + 120_000 : 0
// sleep-ok: how often a held one looks whether it may go on.
const work = setInterval(() => {
  if (Date.now() < heldTo && !existsSync(process.env.HOME + '/go')) return
  clearInterval(work)
  const down = process.env.HOME + '/down'
  const times = existsSync(down) ? Number(readFileSync(down, 'utf8')) : 0
  if (times) {
    writeFileSync(down, String(times - 1))
    console.error(run.device.startsWith('emulator-') ? 'Device ' + run.device + ' was requested, but it is not connected.' : 'iOS driver not ready in time, consider increasing timeout')
    return later('never up', 1, 0)
  }
  // One of two phones side by side takes the file; the other finds none.
  const taken = home + '/fails.json'
  try { renameSync(process.env.HOME + '/fails.json', taken) } catch {}
  const fails = existsSync(taken) ? JSON.parse(readFileSync(taken, 'utf8')) : {}
  writeFileSync(option('--output'), '<testsuite>' + run.flows.map((f) => '<testcase id="' + f + '" name="' + f + '">' + (fails[f] ? '<failure>' + fails[f] + '</failure>' : '') + '</testcase>').join('') + '</testsuite>')
  // A flow's bot that the sandbox's host refused to start on a real agent, once.
  const refused = process.env.HOME + '/refused.txt'
  if (existsSync(refused)) {
    appendFileSync(process.env.HOME + '/.codync-dev-a/refused-real-agents.log', readFileSync(refused, 'utf8'))
    rmSync(refused)
  }
  console.log('[Passed] ' + run.flows[0] + ' (1s)')
  // One that failed ends first, with the other phone's still running.
  if (Object.keys(fails).length) later('end', 1, 0)
  else later('end', 0, 200)
}, 50)
`

const version = JSON.parse(readFileSync(join(root, 'tools/maestro.json'), 'utf8')).version

/** The whole lines of a file another process may be writing: one just made is empty, and its last line may be cut short. */
const jsonLines = (file) => readFileSync(file, 'utf8').split('\n').slice(0, -1).map((line) => JSON.parse(line))

/** A computer with sandboxes a, b, … of this worktree, each with its running iPhone and Android, and the stand-in Maestro. */
function lab(names) {
  // Udids of its own: a run ends what an earlier Maestro left on its simulator, and looks for it among all of this
  // computer's processes, the other tests' included.
  const ios = names.map((name) => ({ name: `Codync ${name}`, serial: randomUUID().toUpperCase(), on: true }))
  const android = names.map((name, i) => ({ name: `codync-${name}`, serial: `emulator-${5554 + 2 * i}`, on: true }))
  const mac = computer({ ios, android })
  names.forEach((name, i) => sandbox(mac.home, name, root, { port: 19390 + i }))
  const bin = join(mac.home, '.cache/codync-maestro', version, 'maestro/bin/maestro')
  mkdirSync(dirname(bin), { recursive: true })
  writeFileSync(bin, MAESTRO, { mode: 0o755 })
  mkdirSync(join(mac.home, '.android'))
  writeFileSync(join(mac.home, '.android/adbkey'), 'key')
  const notes = () => (existsSync(join(mac.home, 'runs.jsonl')) ? jsonLines(join(mac.home, 'runs.jsonl')) : [])
  return {
    ...mac, ios, android, notes,
    run: (args, env) => mac.start('tools/maestro-run.mjs', args, { CODYNC_MAX_PHONES: '3', CODYNC_HEAVY_JOBS: '3', ...env }),
    /** Each Maestro run: what it was given, from when to when. */
    runs: () => notes().filter((n) => n.event === 'start').map((start) => ({ ...start, end: notes().find((n) => n.event !== 'start' && n.output === start.output)?.at })),
    started: (count) => until(() => notes().filter((n) => n.event === 'start').length >= count, { timeout: 120_000, every: 50, what: `${count} Maestro run(s) starting` }),
    /** Lets every Maestro started `HELD` go on. */
    letGo: () => writeFileSync(join(mac.home, 'go'), ''),
  }
}

const HELD = { HELD: '1' }
const says = ({ said }, what) => until(() => what.test(said.stdout), { timeout: 120_000, every: 50, what: `the run saying ${what}` })
const overlap = (a, b) => a.at < b.end && b.at < a.end
const FLOW = ['--flows', 'new-session.yaml']
const leftOn = (device) => new RegExp(`Ending what an earlier Maestro left on ${device}`)
const passes = async ({ ended }) => {
  const { status, stdout, stderr } = await ended
  assert.equal(status, 0, stdout + stderr)
  return stdout
}

/** Its last word is `why`; Node may have said before it that its SQLite is experimental. */
const failsWith = async (ended, why) => {
  const { status, stderr } = await ended
  assert.deepEqual([status, stderr.trim().split('\n').at(-1)], [1, why])
}

/** What the simulator's log says once iOS has nothing left to ask or show over the flows: "Open in “Codync Dev”?" is
 * answered for the links they open, and its typing tip, which takes the keyboard's place once, counts as shown. */
const systemAnswered = (id) => [
  `write com.apple.launchservices.schemeapproval com.apple.CoreSimulator.CoreSimulatorBridge-->codync-dev com.pokai.Codync.ios.dev on ${id}`,
  `write com.apple.keyboard.preferences DidShowContinuousPathIntroduction -bool true on ${id}`,
]

/** What it says once the simulator is readied for flows that clear the app's state, and once that is undone. */
const readied = (id) => [`emptied the Keychain of ${id}`, `write com.apple.Accessibility ReduceMotionEnabled -bool true on ${id}`]
const putBack = (id) => [`delete com.apple.Accessibility ReduceMotionEnabled on ${id}`]

// Each on a computer of its own, so a few at a time.
describe('whole runs', { skip, concurrency: 4 }, () => {
  test("one run's two phones go side by side, each with a Maestro that shares nothing with the other", async () => {
    const mac = lab(['a'])
    const run = mac.run([...FLOW, '--name', 'a', '--phones', 'ios,android'], HELD)
    await mac.started(2)
    mac.letGo()
    const said = await passes(run)
    const [ios, android] = [mac.ios[0].serial, 'emulator-5554'].map((serial) => mac.runs().find((r) => r.device === serial))
    assert.equal(mac.runs().length, 2)
    assert.equal(ios.port % 100, 0)
    // With its host, Maestro takes no other phone when it doesn't find this one.
    assert.deepEqual([android.device, android.host], ['emulator-5554', 'localhost'])
    assert.equal(android.port % 100, 1)
    assert.notEqual(ios.output, android.output)
    assert.equal(dirname(ios.output), join(mac.home, '.maestro/tests'))
    assert.notEqual(ios.home, android.home)
    assert.deepEqual([ios.homeThere, ios.key, android.key, ios.hostPort], [true, true, true, '19390'])
    assert.equal(existsSync(ios.home) || existsSync(android.home), false, 'their home folders go with them')
    assert.equal(readFileSync(join(mac.home, '.android/adbkey'), 'utf8'), 'key', 'the real key stays')
    assert.match(said, new RegExp(`^\\[ios ${mac.ios[0].serial.slice(0, 13)}\\] \\[Passed\\] new-session`, 'm'))
    assert.match(said, /^\[android emulator-5554\] \[Passed\] new-session/m)
  })

  test('runs on different sandboxes go side by side, each driver on a port of its own', async () => {
    const mac = lab(['a', 'b', 'c'])
    const runs = [['a', 'ios'], ['b', 'ios'], ['c', 'android']].map(([name, phone]) => mac.run([...FLOW, '--name', name, '--phones', phone], HELD))
    await mac.started(3)
    mac.letGo()
    await Promise.all(runs.map(passes))
    assert.equal(new Set(mac.runs().flatMap((r) => r.port ?? [])).size, 3)
  })

  test('a second run on a sandbox waits for the first, on its other phone too', async () => {
    const mac = lab(['a'])
    const first = mac.run([...FLOW, '--name', 'a', '--phones', 'ios'], HELD)
    await mac.started(1)
    const second = mac.run([...FLOW, '--name', 'a', '--phones', 'android'])
    await says(second, /Waiting for another run of a \(ios\) to end/)
    mac.letGo()
    await Promise.all([first, second].map(passes))
    const [one, two] = mac.runs()
    assert.equal(overlap(one, two), false)
  })

  test('a run past what the computer carries waits for room instead of failing', async () => {
    const mac = lab(['a', 'b'])
    const room = { CODYNC_MAX_PHONES: '1' }
    const first = mac.run([...FLOW, '--name', 'a', '--phones', 'ios'], { ...room, ...HELD })
    await mac.started(1)
    const second = mac.run([...FLOW, '--name', 'b', '--phones', 'android'], room)
    await says(second, /Waiting for its turn, 0 ahead of it: a \(ios\) still runs, since 1 phone can run flows at once here/)
    mac.letGo()
    await Promise.all([first, second].map(passes))
    const [one, two] = mac.runs()
    assert.equal(overlap(one, two), false)
  })

  test('an iPhone that was shut down opens once its run has its turn, not while that waits, and the prints of a dry run open none', async () => {
    const mac = lab(['a', 'b'])
    const oneJob = { CODYNC_HEAVY_JOBS: '1' }
    const [{ serial }] = mac.ios
    mac.setDevices('ios', [{ ...mac.ios[0], on: false }, mac.ios[1]])
    const { stdout } = await mac.run([...FLOW, '--name', 'a', '--phones', 'ios', '--dry-run']).ended
    assert.match(stdout, new RegExp(`--device ${serial} test`))
    const first = mac.run([...FLOW, '--name', 'b', '--phones', 'ios'], { ...oneJob, ...HELD })
    await mac.started(1)
    const second = mac.run([...FLOW, '--name', 'a', '--devices', serial], oneJob)
    await says(second, /Waiting for its turn/)
    assert.deepEqual(mac.on('ios'), ['Codync b'])
    mac.letGo()
    await Promise.all([first, second].map(passes))
    assert.deepEqual(mac.on('ios').sort(), ['Codync a', 'Codync b'])
    assert.equal(mac.runs()[1].device, serial)
  })

  test('an iPhone past how many may be open waits for a place, and gets that of one nobody uses any more', async () => {
    // Names no other test has: one that any process of this computer names counts as used.
    const [a, b] = ['a', 'b'].map((letter) => `${letter}-${randomUUID().slice(0, 8)}`)
    const mac = lab([a, b])
    const run = (name, env) => mac.run([...FLOW, '--name', name, '--phones', 'ios'], { CODYNC_MAX_PHONES: '1', ...env })
    const aMinuteLater = () => mac.sql('UPDATE simulators SET used = used - 60000')
    mac.setDevices('ios', [{ ...mac.ios[0], on: false }, mac.ios[1]])
    const first = run(b, HELD)
    await mac.started(1)
    const second = run(a)
    await says(second, new RegExp(`Waiting for a place for its simulator, since 1 can be open at once here: Codync ${b} \\(${b} \\(ios\\) runs\\)\\.`))
    mac.letGo()
    await passes(first)
    await says(second, new RegExp(`: Codync ${b} \\(used at \\d\\d:\\d\\d, can be shut down from \\d\\d:\\d\\d\\)\\.`))
    assert.deepEqual(mac.on('ios'), [`Codync ${b}`])
    aMinuteLater()
    await passes(second)
    assert.deepEqual(mac.on('ios'), [`Codync ${a}`])
    aMinuteLater()
    const { status, stderr } = await run(b).ended
    assert.equal(status, 0, stderr)
    assert.match(stderr, new RegExp(`Codync ${b} was shut down at \\d\\d:\\d\\d, to make room for ${a} \\(ios\\)\\. Opening it again\\.`))
    assert.deepEqual(mac.on('ios'), [`Codync ${b}`])
  })

  test("someone's own iPhone named by its udid is not opened, nor CI's", async () => {
    const mac = lab(['a'])
    const own = { name: 'iPhone 17', serial: randomUUID().toUpperCase(), on: false }
    mac.setDevices('ios', [{ ...mac.ios[0], on: false }, own])
    await passes(mac.run([...FLOW, '--name', 'a', '--devices', own.serial]))
    const { status, stderr } = await mac.run([...FLOW, '--name', 'a', '--phones', 'ios'], { CI: 'true' }).ended
    assert.equal(status, 1)
    assert.match(stderr, /No running iPhone simulator "Codync a"/)
    assert.deepEqual(mac.on('ios'), [])
  })

  test("a killed run's place is free again, once the Maestro it left on the phone has ended", async () => {
    const mac = lab(['a', 'b'])
    const beside = mac.run([...FLOW, '--name', 'b', '--phones', 'ios'], HELD)
    const { child, ended } = mac.run([...FLOW, '--name', 'a', '--phones', 'ios,android'], HELD)
    await mac.started(3)
    child.kill('SIGKILL')
    assert.match(await passes(mac.run([...FLOW, '--name', 'a', '--phones', 'ios'])), leftOn(mac.ios[0].serial))
    assert.match(await passes(mac.run([...FLOW, '--name', 'a', '--phones', 'android'])), leftOn('emulator-5554'))
    mac.letGo()
    await Promise.all([ended, passes(beside)])
    const of = (device) => mac.notes().filter((n) => n.device === device).map((n) => n.event)
    assert.deepEqual([of(mac.ios[0].serial), of('emulator-5554'), of(mac.ios[1].serial)], [['start', 'stopped', 'start', 'end'], ['start', 'stopped', 'start', 'end'], ['start', 'end']])
  })

  test('the driver session of a Maestro that was killed itself ends with all it started, and the other phone keeps its own', async () => {
    const mac = lab(['a', 'b'])
    // It is up once its child is; both hold its stdout.
    writeFileSync(join(mac.home, 'bin/xcodebuild'), `#!${process.execPath}
// sleep-ok: the stand-ins last until they are ended.
setInterval(() => {}, 1000)
if (!process.argv.includes('diagnose')) require('node:child_process').spawn(process.execPath, [__filename, 'diagnose'], { stdio: 'inherit' })
else console.log('up')
`, { mode: 0o755 })
    const [its, others] = mac.ios.map(({ serial }) => spawn(join(mac.home, 'bin/xcodebuild'),
      ['test-without-building', '-xctestrun', '/tmp/maestro-driver-ios-config.xctestrun', '-destination', `id=${serial}`, '-derivedDataPath', '/tmp'], { stdio: ['ignore', 'pipe', 'inherit'], detached: true }))
    try {
      await Promise.all([its, others].map((session) => once(session.stdout, 'data')))
      const ended = once(its, 'close')
      assert.match(await passes(mac.run([...FLOW, '--name', 'a', '--phones', 'ios'])), leftOn(mac.ios[0].serial))
      await ended
      assert.deepEqual([others.exitCode, others.signalCode], [null, null])
    } finally {
      process.kill(-others.pid)
    }
  })

  test('iOS has its answer about opening links, and its typing tip shown, before the flows run', async () => {
    const mac = lab(['a'])
    await passes(mac.run([...FLOW, '--name', 'a', '--phones', 'ios,android']))
    assert.deepEqual(mac.log('ios'), systemAnswered(mac.ios[0].serial))
  })

  test('a stopped run stops its Maestro, puts the simulator back and leaves the queue', async () => {
    const mac = lab(['a'])
    const { child, ended } = mac.run(['--flows', 'welcome.yaml', '--name', 'a', '--phones', 'ios'], HELD)
    await mac.started(1)
    child.kill('SIGTERM')
    await failsWith(ended, 'Stopped by SIGTERM.')
    assert.deepEqual(mac.notes().map((n) => n.event), ['start', 'stopped'])
    const id = mac.ios[0].serial
    assert.deepEqual(mac.log('ios'), [...readied(id), ...systemAnswered(id), ...putBack(id)])
    // Its time limit ends it the same way.
    await failsWith(mac.run([...FLOW, '--name', 'a', '--phones', 'ios', '--minutes', '0.01'], HELD).ended, 'Stopped: its 0.01 minutes are up.')
    assert.equal(mac.notes().at(-1).event, 'stopped')
  })

  test('a run whose time is up while its phone is made ready never starts Maestro', async () => {
    const mac = lab(['a'])
    await failsWith(mac.run([...FLOW, '--name', 'a', '--phones', 'ios', '--minutes', '0.00001']).ended, 'Stopped: its 0.00001 minutes are up.')
    assert.deepEqual(mac.notes(), [])
  })

  test('a flow that runs alone goes to one phone after the other, and flows that clear the app come last', async () => {
    const mac = lab(['a'])
    await passes(mac.run(['--flows', 'mcp-access.yaml,new-session.yaml,welcome.yaml', '--name', 'a', '--phones', 'ios,android']))
    const runs = mac.runs()
    assert.deepEqual(runs.map((r) => r.flows[0]), ['new-session', 'new-session', 'mcp-access', 'mcp-access', 'welcome', 'welcome'])
    assert.equal(overlap(runs[2], runs[3]), false)
    for (const [i, run] of runs.entries()) for (const later of runs.slice(i + 1)) if (run.flows[0] !== later.flows[0]) assert.equal(overlap(run, later), false)
  })

  test('a run whose flow reached for a real agent fails and names it, though the flow passed', async () => {
    const mac = lab(['a'])
    const run = () => mac.run([...FLOW, '--name', 'a', '--phones', 'ios'])
    writeFileSync(join(mac.home, '.codync-dev-a/refused-real-agents.log'), 'codex\tinstalled CLI\n')
    await passes(run())
    // An Install the host refused reached no account.
    writeFileSync(join(mac.home, 'refused.txt'), 'kilo\tinstall\n')
    await passes(run())
    writeFileSync(join(mac.home, 'refused.txt'), 'claude\tinstalled CLI\n')
    const { status, stderr } = await run().ended
    assert.equal(status, 1)
    assert.match(stderr, /^  new-session\.yaml: claude installed CLI$/m)
    assert.match(stderr, /scripted agent/)
  })

  test('the runs after one that reached for a real agent still go, and only that one fails', async () => {
    const mac = lab(['a'])
    writeFileSync(join(mac.home, 'refused.txt'), 'claude\tinstalled CLI\n')
    const results = join(mac.home, 'results.jsonl')
    const { ended } = mac.run(['--flows', 'new-session.yaml,welcome.yaml', '--name', 'a', '--phones', 'ios', '--results', results])
    await failsWith(ended, '1 Maestro run(s) failed.')
    assert.match((await ended).stderr, /^  new-session\.yaml: claude installed CLI$/m)
    assert.deepEqual(jsonLines(results), [{ flow: 'new-session.yaml', ok: true, attempt: 1 }, { flow: 'welcome.yaml', ok: true, attempt: 1 }])
  })

  test("a sandbox whose host would start the computer's real agents runs no flow", async () => {
    const mac = lab(['a'])
    rmSync(join(mac.home, '.codync-dev-a/refused-real-agents.log'))
    const { status, stderr } = await mac.run([...FLOW, '--name', 'a', '--phones', 'ios']).ended
    assert.equal(status, 1)
    assert.match(stderr, /npm run dev -- --cdp/)
    assert.deepEqual(mac.notes(), [])
  })

  test('a retry runs what failed, on a simulator booted again, and the results note both attempts', async () => {
    const mac = lab(['a'])
    writeFileSync(join(mac.home, 'fails.json'), JSON.stringify({ history: 'Device became unreachable during tap' }))
    const results = join(mac.home, 'results.jsonl')
    await passes(mac.run(['--flows', 'new-session.yaml,history.yaml', '--name', 'a', '--phones', 'ios', '--retries', '1', '--results', results]))
    assert.deepEqual(mac.runs().map((r) => r.flows), [['history', 'new-session'], ['history']])
    const id = mac.ios[0].serial
    assert.deepEqual(mac.log('ios'), [...systemAnswered(id), `stopped ${id}`, ...systemAnswered(id)])
    assert.deepEqual(jsonLines(results),
      [{ flow: 'history.yaml', ok: false, attempt: 1 }, { flow: 'new-session.yaml', ok: true, attempt: 1 }, { flow: 'history.yaml', ok: true, attempt: 2 }])
  })

  /** A run of a flow that clears the app's state, whose simulator stops answering under it. */
  const hangs = async (retries, fails) => {
    const mac = lab(['a'])
    if (fails) writeFileSync(join(mac.home, 'fails.json'), JSON.stringify({ welcome: fails }))
    const { ended } = mac.run(['--flows', 'welcome.yaml', '--name', 'a', '--phones', 'ios', '--retries', retries], HELD)
    await mac.started(1)
    mac.setDevices('ios', [{ ...mac.ios[0], hung: true }])
    mac.letGo()
    return { mac, ended, id: mac.ios[0].serial }
  }

  test('a simulator that stopped answering boots again before it is put back, for the retry or whatever runs next', async () => {
    const gone = 'Device became unreachable during tap'
    const [again, last] = await Promise.all([hangs('1', gone), hangs('0', gone)])
    await passes(again)
    assert.deepEqual(again.mac.log('ios'), [...readied(again.id), ...systemAnswered(again.id), `stopped ${again.id}`, ...systemAnswered(again.id), ...putBack(again.id)])
    await failsWith(last.ended, '1 Maestro run(s) failed.')
    assert.deepEqual(last.mac.log('ios'), [...readied(last.id), ...systemAnswered(last.id), `stopped ${last.id}`, ...putBack(last.id)])
  })

  test("a simulator that can't be put back fails its run, though the flow passed", async () => {
    const { ended } = await hangs('1')
    await failsWith(ended, '1 Maestro run(s) failed.')
    assert.match((await ended).stderr, /simctl spawn got no answer/)
  })

  /** The sandbox's host, for the setup scripts: `answer` replies to each call of its API, by name. */
  const host = async (t, mac, answer) => {
    const server = createHttpServer((req, res) => res.end(JSON.stringify(answer(basename(req.url)))))
    server.listen(0, '127.0.0.1')
    await once(server, 'listening')
    t.after(() => server.close())
    writeFileSync(join(mac.home, '.codync-dev-a/sandbox.json'), JSON.stringify({ worktree: root, port: server.address().port }))
  }

  /** Whether the lab's iPhone was booted again, as it is before a retry. */
  const bootedAgain = (mac) => existsSync(join(mac.home, 'ios.log')) && mac.log('ios').includes(`stopped ${mac.ios[0].serial}`)

  test("a retry gets a setup of its own, and its phone boots again once the app has heard the first one's bots go", async (t) => {
    const mac = lab(['a'])
    const calls = []
    await host(t, mac, (method) => {
      calls.push(bootedAgain(mac) ? `${method} after the boot` : method)
      return { bot: { id: String(calls.length) } }
    })
    writeFileSync(join(mac.home, 'fails.json'), JSON.stringify({ 'project-provider': 'Assertion is false' }))
    await passes(mac.run(['--flows', 'project-provider.yaml', '--name', 'a', '--phones', 'ios', '--retries', '1']))
    const setup = ['createBot', 'createBot', 'deleteBot', 'deleteBot']
    assert.deepEqual(calls, [...setup, ...setup.map((method) => `${method} after the boot`)])
    assert.equal(mac.runs().length, 2)
  })

  test("a flow that failed isn't left out when its setup finds less on the retry", async (t) => {
    const mac = lab(['a'])
    await host(t, mac, () => ({ bot: { id: '1', cwd: mac.home }, browser: { setup: { state: bootedAgain(mac) ? 'missing' : 'ready' }, open: [{ botId: '1', asks: true }] } }))
    writeFileSync(join(mac.home, 'fails.json'), JSON.stringify({ 'bot-browser': 'Assertion is false' }))
    const { ended } = mac.run(['--flows', 'bot-browser.yaml', '--name', 'a', '--phones', 'ios', '--retries', '1'])
    await failsWith(ended, '1 Maestro run(s) failed.')
    assert.match((await ended).stderr, /bot-browser\.yaml not run: this sandbox has no browser for its bots/)
  })

  test('a stand-in reading the devices while a test changes them finds the whole list', () => {
    const mac = lab(['a'])
    const reading = openSync(join(mac.home, 'android.json'), 'r')
    try {
      mac.setDevices('android', [])
      // What it opened is never emptied under it.
      assert.deepEqual(JSON.parse(readFileSync(reading, 'utf8')), mac.android)
    } finally {
      closeSync(reading)
    }
    assert.deepEqual(mac.on('android'), [])
  })

  test('the Android driver passes over ports held only on the selected emulator', async () => {
    const mac = lab(['a', 'b'])
    const sockets = [
      `tcp   0  0 127.0.0.1:${DRIVER_PORT}  0.0.0.0:*  LISTEN`,
      `tcp6  0  0 :::${DRIVER_PORT + 100}  :::*       LISTEN`,
    ]
    mac.setDevices('android', [mac.android[0], { ...mac.android[1], sockets }])
    await passes(mac.run([...FLOW, '--name', 'b', '--phones', 'android']))
    const port = Number(mac.runs()[0].port)
    assert.ok(port >= DRIVER_PORT + 200 && port % 100 === 0, `unexpected driver port ${port}`)
  })

  test('Maestro starts on an Android once adb reaches every phone it lists', async () => {
    const mac = lab(['a', 'b'])
    const state = (of) => mac.setDevices('android', mac.android.map((phone, i) => (i ? { ...phone, state: of } : phone)))
    // The other emulator boots.
    state('offline')
    const run = mac.run([...FLOW, '--name', 'a', '--phones', 'android'])
    await says(run, /== Maestro run 1\/1/)
    assert.deepEqual(mac.notes(), [])
    state('device')
    await passes(run)
    // It never gets there: the run ends when its time is up, with Maestro not started.
    state('unauthorized')
    await failsWith(mac.run([...FLOW, '--name', 'a', '--phones', 'android', '--minutes', '0.05']).ended, 'Stopped: its 0.05 minutes are up.')
    assert.equal(mac.runs().length, 1)
  })

  test("an Android Maestro didn't find is looked for again, which is no try of the flows", async () => {
    const mac = lab(['a'])
    writeFileSync(join(mac.home, 'down'), '2')
    await passes(mac.run([...FLOW, '--name', 'a', '--phones', 'android']))
    assert.deepEqual(mac.notes().map((n) => n.event), ['start', 'never up', 'start', 'never up', 'start', 'end'])
  })

  test('an emulator adb loses before its ports are read is looked for again too', async () => {
    const mac = lab(['a'])
    writeFileSync(join(mac.home, 'down'), '1')
    const { status, stderr } = await mac.run([...FLOW, '--name', 'a', '--phones', 'android'], { FAIL: 'netstat' }).ended
    assert.equal(status, 0, stderr)
    assert.match(stderr, /device 'emulator-5554' not found/)
    assert.deepEqual(mac.notes().map((n) => n.event), ['start', 'never up', 'start', 'end'])
    // Still a port of its own: one free on this computer.
    for (const { port } of mac.runs()) assert.ok(port >= DRIVER_PORT && port % 100 === 0, `unexpected driver port ${port}`)
  })

  test('a driver that never came up is started again, which is no try of the flows', async () => {
    const mac = lab(['a'])
    const results = join(mac.home, 'results.jsonl')
    const run = () => mac.run([...FLOW, '--name', 'a', '--phones', 'ios', '--results', results])
    writeFileSync(join(mac.home, 'down'), '1')
    await passes(run())
    // Not a third time in a row: then the simulator is booted again, for the run after.
    writeFileSync(join(mac.home, 'down'), '3')
    await failsWith(run().ended, '1 Maestro run(s) failed.')
    assert.deepEqual(mac.notes().map((n) => n.event), ['start', 'never up', 'start', 'end', ...Array(3).fill(['start', 'never up']).flat()])
    const id = mac.ios[0].serial
    assert.deepEqual(mac.log('ios'), [...Array(5).fill(systemAnswered(id)).flat(), `stopped ${id}`])
    assert.deepEqual(jsonLines(results), [{ flow: 'new-session.yaml', ok: true, attempt: 1 }, { flow: 'new-session.yaml', ok: false, unreported: true, attempt: 1 }])
  })

  test("one phone's failure fails the run and leaves the other phone to finish", async () => {
    const mac = lab(['a'])
    writeFileSync(join(mac.home, 'fails.json'), JSON.stringify({ 'new-session': 'Assertion is false' }))
    const run = mac.run([...FLOW, '--name', 'a', '--phones', 'ios,android'], HELD)
    await mac.started(2)
    mac.letGo()
    await failsWith(run.ended, '1 Maestro run(s) failed.')
    assert.deepEqual(mac.notes().map((n) => n.event), ['start', 'start', 'end', 'end'])
  })
})
