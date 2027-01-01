// Checks tools/open-simulators.mjs: an iPhone simulator nobody uses is shut down by itself and opened again by whoever needs
// it, one in use never is, against stand-ins for simctl (phone-stand-ins.mjs): node tools/open-simulators-test.mjs
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { existsSync, mkdirSync, symlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, describe, test } from 'node:test'
import { iosSimulator } from './ios-simulator.mjs'
import { close, forget, idleMinutes, inUse, markClosing, openNow, PREFIX, seenIn, settle, tested, usedByHand, watch } from './open-simulators.mjs'
import { computer, root, skip } from './phone-stand-ins.mjs'
import { once } from './queue-db.mjs'
import { until } from './until.mjs'

/** How long a simulator goes unused in these tests before it is shut down: 1.2 s. */
const IDLE = { CODYNC_SIMULATOR_IDLE_MINUTES: '0.02' }
/** Longer than the other tests, which share this process, hold one up on a busy computer. */
const LONG = { CODYNC_SIMULATOR_IDLE_MINUTES: '0.5' }
const TOOL = 'tools/ios-simulator.mjs'
const patience = { timeout: 60_000, every: 50 }
/** Waits for the end of the process `pid`. */
const ended = (pid) => until(() => spawnSync('ps', ['-p', String(pid)]).status, { ...patience, what: `the end of process ${pid}` })

const started = []
after(() => started.forEach((child) => child.kill()))
/** Starts a process that ends once its stdin does, and with these tests at the latest. */
function begin(command, args, options) {
  const child = spawn(command, args, { stdio: ['pipe', 'ignore', 'inherit'], ...options })
  started.push(child)
  return child
}

/** A Mac with the simulators of sandboxes a and b, the second shut down, and someone's own; each with a udid no other test's has. */
function lab() {
  const [a, b, own] = [['Codync a', true], ['Codync b', false], ['iPhone 17', true]].map(([name, on]) => ({ name, serial: randomUUID().toUpperCase(), on }))
  const mac = computer({ ios: [a, b, own] })
  const file = join(mac.home, '.cache/codync-maestro/queue.db')
  const { row } = mac
  const isOn = (one) => mac.on('ios').includes(one.name)
  return {
    ...mac, a, b, own, file, isOn,
    tool: (args, env = IDLE) => mac.run(TOOL, args, env),
    /** It is shut down, and what looked after it is done. */
    closed: (one) => until(() => !isOn(one) && !row(one)?.watcher && !row(one)?.closer, { ...patience, what: `${one.name} being shut down` }),
    /** The process that looks after it, once one does. */
    watcher: (one) => until(() => row(one)?.watcher, { ...patience, what: `what looks after ${one.name}` }),
    /** It stays open for several times as long as it takes to shut down one nobody uses. */
    async stays(one) {
      const { used } = row(one)
      await until(() => row(one).used - used > 4_000, { ...patience, what: `${one.name} being used on and on` })
      assert.ok(isOn(one))
    },
    /** A process that names a simulator, started by hand, as `ps` shows it. */
    byHand: (program, ...args) => begin('/bin/sh', ['-c', 'read _', ...args], { argv0: program }),
  }
}

/** Runs `work` in this process as on that computer, whose simulators stay open. */
async function on(mac, work) {
  const before = { ...process.env }
  Object.assign(process.env, { HOME: mac.home, PATH: `${mac.home}/bin:/bin`, CODYNC_SIMULATOR_IDLE_MINUTES: '0' })
  delete process.env.CI
  try {
    return await work()
  } finally {
    for (const name of Object.keys(process.env)) delete process.env[name]
    Object.assign(process.env, before)
  }
}

test('ten minutes without use, or as long as CODYNC_SIMULATOR_IDLE_MINUTES says, 0 for never', () => {
  assert.equal(idleMinutes({}), 10)
  assert.equal(idleMinutes({ CODYNC_SIMULATOR_IDLE_MINUTES: '30' }), 30)
  assert.equal(idleMinutes({ CODYNC_SIMULATOR_IDLE_MINUTES: '0' }), 0)
  for (const wrong of ['', 'x', '-1']) assert.equal(idleMinutes({ CODYNC_SIMULATOR_IDLE_MINUTES: wrong }), 10)
})

test('it looks after the simulators ios-simulator.mjs names, and no others', () => {
  assert.equal(PREFIX, iosSimulator.prefix)
})

test('what the processes tell of a simulator', () => {
  const one = { udid: '0A8A572C-9786-4DB3-BE6E-C09C02FCB82D', name: 'Codync a' }
  const at = 'Thu Dec 31 11:33:39 2026', began = Date.parse(at)
  const seen = (args, parent = 500) => seenIn(`  400     1 ${at}     /sbin/launchd\n51193 ${parent} ${at}     ${args}\n`, one)
  const devices = `/Users/me/Library/Developer/CoreSimulator/Devices/${one.udid}/data`
  assert.deepEqual(seen(`launchd_sim ${devices}/var/run/launchd_bootstrap.plist`, 1), { open: true, busy: false, used: 0 })
  assert.deepEqual(seen(`${devices}/Containers/Bundle/Application/A3ED/Codync Dev.app/Codync Dev`), { open: false, busy: false, used: 0 }, 'an app in it is no use of it')
  for (const work of [
    `/Applications/Xcode.app/Contents/Developer/usr/bin/xcodebuild test -scheme Kit -destination platform=iOS Simulator,id=${one.udid}`,
    'xcodebuild test -destination platform=iOS Simulator,name=Codync a,OS=latest',
    `/opt/homebrew/opt/openjdk@21/bin/java -classpath /Users/me/.maestro/lib/* maestro.cli.AppKt --device ${one.udid} test a.yaml`,
  ]) assert.deepEqual(seen(work), { open: false, busy: true, used: began }, work)
  for (const passing of [`simctl spawn ${one.udid} log stream --style syslog`, `/bin/zsh -c xcrun simctl io ${one.udid.toLowerCase()} screenshot a.png`]) {
    assert.deepEqual(seen(passing), { open: false, busy: false, used: began }, passing)
  }
  const driver = `/Applications/Xcode.app/Contents/Developer/usr/bin/xcodebuild test-without-building -xctestrun /tmp/${one.udid}1/maestro-driver-ios-config.xctestrun -destination id=${one.udid}`
  assert.equal(seen(driver).busy, true)
  assert.equal(seen(driver, 1).busy, false, 'one whose Maestro was killed goes on for ever')
  for (const other of ['xcodebuild test -destination name=Codync a-pictures', 'xcodebuild test -destination id=37BEE128-263C-4231-84A6-B6A9D1FFF1E1', 'xcodebuild build']) {
    assert.deepEqual(seen(other), { open: false, busy: false, used: 0 }, other)
  }
})

describe('on a Mac', { skip, concurrency: 4 }, () => {
  test('one nobody uses is shut down by itself, which `serial` explains, and `start` opens it again', async () => {
    const mac = lab()
    assert.equal(mac.tool(['start', 'a']).stdout, `${mac.a.serial}\n`)
    await mac.closed(mac.a)
    const asked = mac.tool(['serial', 'a'])
    assert.deepEqual([asked.status, asked.stdout], [0, '\n'])
    assert.match(asked.stderr, /^Codync a was shut down at \d\d:\d\d, after 0\.02 minutes without use\. `node tools\/ios-simulator\.mjs start a` opens it again: its apps, sign-in and pairing/)
    const again = mac.tool(['start', 'a'])
    assert.deepEqual([again.stdout, mac.isOn(mac.a)], [`${mac.a.serial}\n`, true])
    assert.match(again.stderr, /^Codync a was shut down at .* without use\. Opening it again\.$/m)
    await mac.closed(mac.a)
    assert.deepEqual(mac.log('ios'), Array(2).fill(`stopped ${mac.a.serial}`))
    assert.ok(mac.isOn(mac.own))
  })

  test('one a run has in the queue stays open however long that takes, by its name too, and its idle time counts from the end', async () => {
    const mac = lab()
    mac.tool(['start', 'a'])
    for (const phone of [mac.a.serial, mac.a.name]) {
      const end = mac.takesTurn('a (ios)', [phone], IDLE)
      await mac.stays(mac.a)
      end()
    }
    await mac.closed(mac.a)
  })

  test('an Xcode test holds the simulators it names, one it opens itself too, and leaves none open', async () => {
    const mac = lab()
    symlinkSync(process.execPath, join(mac.home, 'bin/node'))
    writeFileSync(join(mac.home, 'bin/python3'), '#!/bin/sh\n', { mode: 0o755 })
    writeFileSync(join(mac.home, 'bin/xcodebuild'), `#!/bin/sh\nxcrun simctl bootstatus ${mac.b.serial} -b\nread _\n`, { mode: 0o755 })
    const env = { ...process.env, CI: '', HOME: mac.home, PATH: `${mac.home}/bin:/bin:/usr/bin`, ...IDLE }
    const build = spawnSync('/bin/sh', [join(root, 'tools/xcodebuild.sh'), 'build', '-destination', `id=${mac.a.serial}`], { env, input: '\n' })
    assert.equal(build.status, 0, String(build.stderr))
    assert.equal(mac.row(mac.a), undefined, 'a build uses no simulator')
    // b was in a window, until somebody shut it down by hand: the test opens it without one.
    mac.tool(['start', 'b', '--window'])
    mac.setDevices('ios', [mac.a, mac.b, mac.own])
    const run = begin('/bin/sh', [join(root, 'tools/xcodebuild.sh'), 'test', '-scheme', 'Kit', '-destination', `platform=iOS Simulator,id=${mac.a.serial}`, '-destination', `id=${mac.b.serial},arch=arm64`, '-destination', `id=${mac.own.serial}`], { env })
    await until(() => mac.isOn(mac.b), { ...patience, what: 'the test opening b' })
    assert.deepEqual(mac.sql('SELECT phones FROM runs').map(({ phones }) => JSON.parse(phones)), [[mac.a, mac.b, mac.own].map(({ serial }) => serial)])
    await Promise.all([mac.stays(mac.a), mac.stays(mac.b)])
    run.stdin.end('\n')
    await Promise.all([mac.closed(mac.a), mac.closed(mac.b)])
    assert.deepEqual([mac.isOn(mac.own), mac.row(mac.own)], [true, undefined], "someone's own simulator stays")
  })

  test('a test started without the queue keeps it open, a command someone forgot does not', async () => {
    const mac = lab()
    const forgotten = mac.byHand('simctl', 'spawn', mac.a.serial, 'log', 'stream')
    for (const [program, ...args] of [['xcodebuild', 'test', '-destination', `id=${mac.a.serial}`], ['java', 'maestro.cli.AppKt', '--device', mac.a.serial, 'test', 'a.yaml']]) {
      mac.tool(['start', 'a'])
      const working = mac.byHand(program, ...args)
      await mac.stays(mac.a)
      working.stdin.end()
      await mac.closed(mac.a)
    }
    assert.equal(forgotten.exitCode, null, 'it still runs')
    forgotten.stdin.end()
  })

  test('one opened with --window stays open, also when a flow run or `start` finds it so, until it is stopped', async () => {
    const mac = lab()
    mac.tool(['start', 'a'], LONG)
    const watcher = await mac.watcher(mac.a)
    mac.tool(['start', 'a', '--window'])
    // What looked after it sees that and ends.
    await ended(watcher)
    mac.tool(['start', 'a'])
    mac.tool(['serial', 'a'])
    assert.deepEqual([mac.isOn(mac.a), mac.row(mac.a).shown, mac.row(mac.a).watcher], [true, 1, null])
    mac.tool(['stop', 'a'])
    mac.tool(['start', 'a'])
    await mac.closed(mac.a)
  })

  test('a time given for one that is open counts from then on, for who gives none too, until it is opened anew', async () => {
    const mac = lab()
    const NONE = { CODYNC_SIMULATOR_IDLE_MINUTES: '' }
    mac.tool(['start', 'a'], LONG)
    const watcher = await mac.watcher(mac.a)
    mac.tool(['start', 'a'], { CODYNC_SIMULATOR_IDLE_MINUTES: '0' })
    mac.tool(['serial', 'a'], NONE)
    await ended(watcher)
    assert.deepEqual([mac.isOn(mac.a), mac.row(mac.a).idle, mac.row(mac.a).watcher], [true, 0, null], '0 leaves it open')
    mac.tool(['start', 'a'], LONG)
    await mac.watcher(mac.a)
    mac.tool(['serial', 'a'], IDLE)
    mac.tool(['serial', 'a'], NONE)
    await mac.closed(mac.a)
    mac.tool(['start', 'a'], NONE)
    assert.equal(mac.row(mac.a).idle, 10)
    mac.tool(['stop', 'a'], NONE)
  })

  test('one process looks after a simulator: it runs out of no checkout, outlasts who asked for it and ends with the simulator', async () => {
    const mac = lab()
    const args = (pid) => spawnSync('ps', ['-o', 'args=', '-p', String(pid)], { encoding: 'utf8' }).stdout.trim()
    mac.tool(['start', 'a'], LONG)
    const first = await mac.watcher(mac.a)
    mac.tool(['stop', 'a'], LONG)
    assert.equal(mac.row(mac.a), undefined, 'whoever stopped it needs no word of it')
    // Opened again before the first one has looked: that one leaves it to the new one.
    mac.tool(['start', 'a'], LONG)
    const watcher = await mac.watcher(mac.a)
    await ended(first)
    const runs = () => args(watcher)
    assert.match(runs(), new RegExp(`${mac.a.serial}.*Codync a$`))
    assert.ok(!runs().includes(root), 'its command line names no file of the checkout, where the clean-up of a task looks')
    mac.tool(['start', 'a'], LONG)
    // A second one that starts all the same ends at once.
    const second = mac.node(['-e', `import(${JSON.stringify(join(root, 'tools/open-simulators.mjs'))}).then((it) => it.watch('${mac.a.serial}'))`], LONG)
    assert.equal(second.status, 0, second.stderr)
    assert.equal(mac.row(mac.a).watcher, watcher)
    // By hand, past the tool.
    mac.setDevices('ios', [{ ...mac.a, on: false }])
    await ended(watcher)
    assert.equal(mac.row(mac.a), undefined)
  })

  test('one that another process shuts down to make room keeps word of it, and stays open when that process dies first', async () => {
    const mac = lab()
    mac.tool(['start', 'a'], LONG)
    // Used just now, so that it isn't its idle time that shuts it down.
    const mark = (pid) => mac.sql('UPDATE simulators SET used = ?, closer = ?, closer_started = ?, closed = ?, why = ?', Date.now(), pid, performance.timeOrigin, Date.now(), 'to make room for b (ios)')
    mark(spawnSync('/bin/echo').pid)
    await until(() => !mac.row(mac.a).closed, { ...patience, what: 'the mark of the one that died going away' })
    assert.ok(mac.isOn(mac.a))
    mark(process.pid)
    mac.setDevices('ios', [{ ...mac.a, on: false }])
    mac.sql('UPDATE simulators SET closer = NULL')
    await mac.closed(mac.a)
    assert.match(mac.tool(['serial', 'a']).stderr, /^Codync a was shut down at \d\d:\d\d, to make room for b \(ios\)\./)
  })

  test("Claude Code's hook counts a simctl command as a use, and refuses one that asks a simulator shut down since, with the command that opens it", () => {
    const mac = lab()
    for (const name of ['a', 'b']) mac.tool(['start', name], {})
    mac.setDevices('ios', [mac.a, mac.b])
    mac.sql('UPDATE simulators SET closed = ?, why = ? WHERE udid = ?', Date.now(), 'after 10 minutes without use', mac.b.serial)
    // Each one's checkout, with an id in its path, as a task's worktree has it.
    const [inA, inB] = ['a', 'b'].map((name) => join(mac.home, 'worktrees', randomUUID(), name))
    for (const checkout of [inA, inB]) mkdirSync(join(checkout, '.git'), { recursive: true })
    const env = { HOME: mac.home, PATH: `${mac.home}/bin:/bin`, CODYNC_SIMULATOR_IDLE_MINUTES: '0' }
    const hook = (command, cwd = mac.home) => {
      const { status, stderr } = spawnSync(process.execPath, [join(root, 'tools/hooks/bash-guard.mjs')], { env, input: JSON.stringify({ cwd, tool_input: { command } }), encoding: 'utf8' })
      return { status, stderr }
    }
    const { a: { serial: a }, b: { serial: b } } = mac
    for (const [command, cwd] of [[`xcrun simctl io ${a} screenshot a.png`], [`cd ${inA} && xcrun simctl io "$SIM" screenshot a.png`, inA], ['xcrun simctl io booted screenshot a.png', inA]]) {
      mac.sql('UPDATE simulators SET used = 0')
      assert.deepEqual(hook(command, cwd), { status: 0, stderr: '' }, command)
      assert.ok(mac.row(mac.a).used > 0, command)
    }
    for (const [command, cwd] of [[`xcrun simctl launch ${b} app`], [`cd ${inB} && SIM=$(cat udid); xcrun simctl io "$SIM" screenshot b.png`, join(inB, 'apps')]]) {
      const { status, stderr } = hook(command, cwd)
      assert.equal(status, 2, command)
      assert.match(stderr, /^Codync b was shut down at \d\d:\d\d, after 10 minutes without use\. `node "\/.*\/tools\/ios-simulator\.mjs" start b` opens it again/)
    }
    for (const command of [`node tools/ios-simulator.mjs start b && xcrun simctl launch ${b} app`, `xcrun simctl list devices | grep ${b}`, `xcrun simctl delete ${b}`, `echo "simctl launch ${b}"`]) {
      assert.deepEqual(hook(command), { status: 0, stderr: '' }, command)
    }
    // One that asks another simulator, in the checkout whose own was shut down.
    for (const command of [`xcrun simctl io ${mac.own.serial} screenshot c.png`, `cd ${inB} && SIM=${mac.own.serial}; xcrun simctl io "$SIM" screenshot c.png`, 'xcrun simctl io booted screenshot c.png']) {
      assert.deepEqual(hook(command, inB), { status: 0, stderr: '' }, command)
    }
  })

  test('CI looks after none', () => {
    const mac = lab()
    assert.equal(mac.tool(['start', 'a'], { ...IDLE, CI: 'true' }).stdout, `${mac.a.serial}\n`)
    assert.equal(existsSync(mac.file), false)
  })

  test('a deleted one leaves nothing', () => {
    const mac = lab()
    mac.tool(['start', 'a'], {})
    assert.ok(mac.row(mac.a))
    mac.tool(['delete', 'a'], {})
    assert.equal(mac.row(mac.a), undefined)
  })
})

test('whoever wants a simulator that is being shut down waits until it is, unless the process that did so died', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    const closing = (pid) => mac.sql('UPDATE simulators SET closer = ?, closer_started = ?, closed = ?, why = ? WHERE udid = ?', pid, performance.timeOrigin, Date.now(), 'after 10 minutes without use', mac.a.serial)
    inUse({ udid: mac.a.serial, name: mac.a.name })
    closing(process.pid)
    let done = false
    const waiting = settle(mac.a.serial).finally(() => { done = true })
    await new Promise(setImmediate)
    assert.equal(done, false)
    // Someone who types a command by hand can't wait: it is told.
    assert.match(usedByHand(`xcrun simctl launch ${mac.a.serial} app`).why, /Codync a was shut down/)
    mac.sql('UPDATE simulators SET closer = NULL WHERE udid = ?', mac.a.serial)
    assert.match((await waiting).how, /start a` opens it again/)
    closing(999_999_999)
    assert.ok(await settle(mac.a.serial))
  })
})

test('whoever wants a simulator that is open uses it from then on, and one a test was on stays that', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    inUse({ udid: mac.a.serial, name: mac.a.name, tested: true })
    mac.sql('UPDATE simulators SET used = 0')
    assert.equal(await settle(mac.a.serial), null)
    const now = mac.row(mac.a)
    assert.deepEqual([now.used > 0, now.tested], [true, 1])
  })
})

test('one that a run gets as it is about to be shut down stays open', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    inUse({ udid: mac.a.serial, name: mac.a.name })
    const marked = () => {
      once((db) => markClosing(db, mac.a.serial, 'to make room for b (ios)'))
      return mac.row(mac.a)
    }
    const row = marked()
    // As a run of an older checkout does, which waits for no shutdown.
    mac.sql('INSERT INTO runs (pid, started, sandbox, phones, label, lanes) VALUES (?, ?, ?, ?, ?, ?)', process.pid, performance.timeOrigin, 'a', JSON.stringify([mac.a.serial]), 'a (ios)', '[0]')
    assert.equal(close(row), false)
    assert.deepEqual([mac.isOn(mac.a), mac.row(mac.a).closer, mac.row(mac.a).closed], [true, null, null])
    mac.sql('DELETE FROM runs')
    assert.equal(close(marked()), true)
    assert.equal(mac.isOn(mac.a), false)
  })
})

describe('what looks after one, while another process shuts it down', { skip }, () => {
  /** A simulator that nothing looks after yet, though it is to be shut down once it is idle. */
  const unwatched = (mac) => {
    inUse({ udid: mac.a.serial, name: mac.a.name })
    mac.sql('UPDATE simulators SET idle = ?', IDLE.CODYNC_SIMULATOR_IDLE_MINUTES)
  }

  test('leaves the mark of that process, or whoever wants the simulator would no longer wait for it', () => {
    const mac = lab()
    return on(mac, async () => {
      unwatched(mac)
      once((db) => markClosing(db, mac.a.serial, 'to make room for b (ios)'))
      // It has looked once when this returns.
      const watching = watch(mac.a.serial)
      const { watcher, closer } = mac.row(mac.a)
      forget(mac.a.serial)
      await watching
      assert.deepEqual([watcher, closer], [process.pid, process.pid])
    })
  })

  test('leaves word of why, also when that happens as it looks', () => {
    const mac = lab()
    return on(mac, async () => {
      unwatched(mac)
      // Whoever reads the process list then finds the simulator gone.
      writeFileSync(join(mac.home, 'bin/simulators-in-ps'), `#!${process.execPath}
const { DatabaseSync } = require('node:sqlite')
new DatabaseSync('${mac.file}').exec("UPDATE simulators SET closed = 1, why = 'to make room for b (ios)'")
`)
      await watch(mac.a.serial)
      assert.deepEqual([mac.row(mac.a)?.why, mac.row(mac.a)?.watcher], ['to make room for b (ios)', null])
    })
  })
})

test('who wants to open one sees what is open now: one being shut down has gone, one opened since the list was made is there', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    const at = Date.now() - 1, minute = 60_000
    const listed = [mac.a, mac.b, mac.own].map(({ name, serial, on }) => ({ udid: serial, name, state: on ? 'Booted' : 'Shutdown' }))
    const seen = () => once((db) => openNow(db, listed, at)).map(({ name, used, spare, stays }) => [name, stays, spare - (used ?? 0)])
    assert.deepEqual(seen(), [['Codync a', false, Infinity], ['iPhone 17', true, Infinity]], 'nobody noted when either was used')
    inUse({ udid: mac.a.serial, name: mac.a.name })
    inUse({ udid: mac.b.serial, name: mac.b.name, tested: true })
    assert.deepEqual(seen(), [['Codync a', false, 5 * minute], ['iPhone 17', true, Infinity], ['Codync b', false, minute]])
    inUse({ udid: mac.b.serial, name: mac.b.name, shown: true })
    once((db) => markClosing(db, mac.a.serial, 'to make room for b (ios)'))
    assert.deepEqual(seen(), [['iPhone 17', true, Infinity], ['Codync b', true, 5 * minute]])
    once((db) => db.prepare('UPDATE simulators SET closer = ? WHERE udid = ?').run(spawnSync('/bin/echo').pid, mac.a.serial))
    assert.deepEqual(seen(), [['Codync a', false, 5 * minute], ['iPhone 17', true, Infinity], ['Codync b', true, 5 * minute]], 'who was about to shut it down was killed first')
    once((db) => db.prepare('UPDATE simulators SET closer = NULL, closed = 1 WHERE udid = ?').run(mac.a.serial))
    assert.deepEqual(seen()[0], ['Codync a', false, Infinity], 'shut down, and opened again past the scripts')
  })
})

test('an Xcode test waits for the shutdown of its simulator, and uses it from then on: Xcode opens it again', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    inUse({ udid: mac.a.serial, name: mac.a.name })
    once((db) => markClosing(db, mac.a.serial, 'to make room for b (ios)'))
    let done = false
    const waiting = tested([mac.a.serial]).finally(() => { done = true })
    await new Promise(setImmediate)
    assert.equal(done, false)
    mac.sql('UPDATE simulators SET closer = NULL')
    await waiting
    const now = mac.row(mac.a)
    assert.deepEqual([now.closed, now.tested], [null, 1])
  })
})

test("an Xcode test on someone's own simulator is none of ours", { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    await tested([mac.own.serial])
    assert.equal(mac.row(mac.own), undefined)
  })
})

test("a command by hand counts as a use of the simulator it names, else of the checkout's own, and is told when that one was shut down", { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    assert.equal(usedByHand(`xcrun simctl io ${mac.a.serial} screenshot a.png`, 'Codync a'), null, 'no queue yet')
    inUse({ udid: mac.a.serial, name: mac.a.name })
    inUse({ udid: mac.b.serial, name: mac.b.name })
    const notes = (text, own) => {
      mac.sql('UPDATE simulators SET used = 0')
      assert.equal(usedByHand(text, own), null)
      return mac.sql('SELECT name FROM simulators WHERE used > 0').map(({ name }) => name)
    }
    assert.deepEqual(notes(`xcrun simctl io ${mac.a.serial.toLowerCase()} screenshot a.png`, 'Codync b'), ['Codync a'])
    assert.deepEqual(notes('xcrun simctl launch "Codync b" app', 'Codync a'), ['Codync b'])
    assert.deepEqual(notes('xcrun simctl launch "$UDID" app', 'Codync a'), ['Codync a'])
    assert.deepEqual(notes('xcrun simctl launch "$UDID" app', 'Codync other'), [])
    mac.sql('UPDATE simulators SET closed = ?, why = ?', Date.now(), 'after 10 minutes without use')
    const told = usedByHand('xcrun simctl launch "$UDID" app', 'Codync b', '/a checkout/tools/ios-simulator.mjs')
    assert.match(`${told.why} ${told.how}`, /^Codync b was shut down at .* `node \/a checkout\/tools\/ios-simulator\.mjs start b` opens it again/)
    // Opened some other way since: a use like any other.
    assert.equal(usedByHand('xcrun simctl launch "$UDID" app', 'Codync a'), null)
    assert.equal(mac.row(mac.a).closed, null)
  })
})

test('one that was deleted past the tool is no word on the new one of its name', { skip }, () => {
  const mac = lab()
  return on(mac, async () => {
    inUse({ udid: mac.b.serial, name: mac.b.name })
    mac.sql('UPDATE simulators SET closed = ?, why = ? WHERE udid = ?', Date.now(), 'after 10 minutes without use', mac.b.serial)
    mac.setDevices('ios', [mac.a])
    mac.tool(['start', 'b'], {})
    for (const command of ['xcrun simctl io "$SIM" screenshot b.png', 'xcrun simctl launch "Codync b" app']) assert.equal(usedByHand(command, mac.b.name), null, command)
    assert.deepEqual(mac.sql('SELECT udid FROM simulators').map(({ udid }) => udid), ['UDID-NEW'])
  })
})
