// Checks who may open an iPhone simulator and which one is shut down for it (tools/simulator-places.mjs, the queue's part of
// it in work-queue.mjs), against stand-ins for simctl (phone-stand-ins.mjs): node tools/simulator-places-test.mjs
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, describe, test } from 'node:test'
import { computer, root, skip } from './phone-stand-ins.mjs'
import { until } from './until.mjs'
import { idleJob, nextRuns, waitsFor } from './work-queue.mjs'

const MINUTE = 60_000
const NOW = Date.now()
/** A simulator that is open: last used so many minutes ago, by hand unless `tested`. */
const open = (letter, ago, { tested = false, ...more } = {}) => ({ udid: `udid ${letter}`, name: `Codync ${letter}`, stays: false, used: NOW - ago * MINUTE, spare: NOW + ((tested ? 1 : 5) - ago) * MINUTE, ...more })
const unknown = (letter) => open(letter, 0, { used: undefined, spare: Infinity })
/** A run on the simulators of these letters; one that has its turn has `lanes`. */
const flow = (id, letters, more) => ({ id, sandbox: '', phones: [...letters].map((letter) => `Codync ${letter}`), label: `flow ${letters}`, lanes: null, ...more })
const build = (id, more) => ({ id, sandbox: '', phones: [], label: `build ${id}`, lanes: null, ...more })
const running = { lanes: [0] }

/** What may start now: each run's id with the simulators shut down for it, and who waits for phones. */
function look(runs, simulators, { limit = 2, jobs = 2 } = {}) {
  const { next, held } = nextRuns(runs, { limit, jobs, simulators })
  return { starts: Object.fromEntries([...next].map(([id, closes]) => [id, closes.map(({ name }) => name.at(-1)).join('')])), waits: [...held.keys()] }
}

test('a simulator is opened while there is room, and else the one unused for longest is shut down for it', () => {
  assert.deepEqual(look([flow(1, 'c')], [open('a', 0)]), { starts: { 1: '' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c')], [open('a', 7), open('b', 9)]), { starts: { 1: 'b' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c'), flow(2, 'd')], [open('a', 7), open('b', 9)]), { starts: { 1: 'b', 2: 'a' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c')], [open('a', 7)], { limit: 1 }), { starts: { 1: 'a' }, waits: [] })
})

test('one that is open needs no place, however many are', () => {
  assert.deepEqual(look([flow(1, 'a')], [open('a', 0), open('b', 0), open('c', 0)]), { starts: { 1: '' }, waits: [] })
})

test('one used by hand stays open for five minutes, one a test ran on for one', () => {
  assert.deepEqual(look([flow(1, 'c')], [open('a', 4.9), open('b', 0.9, { tested: true })]), { starts: {}, waits: [1] })
  assert.deepEqual(look([flow(1, 'c')], [open('a', 4.9), open('b', 1.1, { tested: true })]), { starts: { 1: 'b' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c')], [open('a', 5.1), open('b', 0.9, { tested: true })]), { starts: { 1: 'a' }, waits: [] })
})

test('one a run is on is never shut down, nor one nobody knows the last use of', () => {
  assert.deepEqual(look([flow(1, 'a', running), flow(2, 'c')], [open('a', 90), unknown('b')]), { starts: {}, waits: [2] })
  // What a run opens counts from its turn on, before it is open.
  assert.deepEqual(look([flow(1, 'a', running), flow(2, 'b', running), flow(3, 'c')], [], { jobs: 3 }), { starts: {}, waits: [3] })
  assert.deepEqual(look([flow(1, 'a', running), flow(2, 'c')], [open('b', 0)]), { starts: {}, waits: [2] }, 'with the one in use it would be a third')
})

test("somebody's own and those in a window count and are never shut down, and leave the worktrees one place", () => {
  const own = { udid: 'udid own', name: 'iPhone 17', stays: true, spare: Infinity }
  const shown = open('w', 90, { stays: true })
  assert.deepEqual(look([flow(1, 'c')], [own, open('a', 9)]), { starts: { 1: 'a' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c')], [own, shown]), { starts: { 1: '' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c'), flow(2, 'd')], [own, shown]), { starts: { 1: '' }, waits: [2] })
})

test('where more are open than may be, one goes for one', () => {
  assert.deepEqual(look([flow(1, 'd')], [unknown('a'), unknown('b'), open('c', 9)]), { starts: { 1: 'c' }, waits: [] })
})

test('a run on more simulators than there are places has them all to itself', () => {
  assert.deepEqual(look([flow(1, 'ab')], [], { limit: 1 }), { starts: { 1: '' }, waits: [] })
  assert.deepEqual(look([flow(1, 'ab')], [open('a', 0), open('c', 9)], { limit: 1 }), { starts: { 1: 'c' }, waits: [] })
  assert.deepEqual(look([flow(1, 'c', running), flow(2, 'ab')], [open('c', 9)], { limit: 1 }), { starts: {}, waits: [2] })
})

test('one that waits for a place holds no place in the queue, and no work behind it back', () => {
  const runs = [build(1, { lanes: [] }), flow(2, 'c'), build(3)]
  const busy = [open('a', 0), open('b', 0)]
  assert.deepEqual(look(runs, busy), { starts: { 3: '' }, waits: [2] })
  // The build looks without the simulators: it goes by what the flow run found.
  assert.deepEqual(look([runs[0], { ...runs[1], place: 1 }, runs[2]], null), { starts: { 3: '' }, waits: [2] })
  // Once it could open its own, it goes first, and it takes both places or none.
  assert.deepEqual(look(runs, [open('a', 9), open('b', 0)]), { starts: { 2: 'a' }, waits: [] })
  assert.deepEqual(look([runs[0], build(4, { lanes: [] }), ...runs.slice(1)], [open('a', 9), open('b', 0)]), { starts: {}, waits: [] })
})

test('whoever waits gets the first simulator nobody is on: later tests can keep only the others in use', () => {
  const runs = [flow(1, 'a', running), flow(3, 'c'), flow(4, 'b'), flow(5, 'a')]
  const both = [open('a', 0), open('b', 0.5, { tested: true })]
  assert.deepEqual(look(runs, both, { jobs: 9 }), { starts: {}, waits: [3, 4, 5] })
  assert.deepEqual(look(runs, [both[0], open('b', 1.5, { tested: true })], { jobs: 9 }), { starts: { 3: 'b' }, waits: [4, 5] })
  // The run on a ended while b was still in use: a is the first to come free, and b goes on.
  assert.deepEqual(look([flow(3, 'c'), flow(4, 'b'), flow(5, 'a')], [open('a', 0, { tested: true }), open('b', 0)], { jobs: 9 }), { starts: { 4: '' }, waits: [3, 5] })
})

test("the simulator of a test that came first isn't shut down for a later one, except for what a job with a place starts", () => {
  const first = [build(1, { lanes: [] }), flow(2, 'a', { sandbox: 'busy' }), { ...build(9, { lanes: [] }), sandbox: 'busy' }]
  assert.deepEqual(look([...first, flow(10, 'c')], [open('a', 9)], { limit: 1, jobs: 9 }), { starts: {}, waits: [2, 10] })
  assert.deepEqual(look([...first, flow(10, 'c', { parent: 1 })], [open('a', 9)], { limit: 1, jobs: 9 }), { starts: { 10: 'a' }, waits: [2] })
})

for (const jobs of [3, 9]) test(`nobody waits for ever, though others keep both simulators and ${jobs} heavy jobs going`, () => {
  /** Who is in the queue, by id, with the minutes it takes; which simulators are open, and the minute each was last used. */
  const runs = [], used = new Map([['a', 0], ['b', 0]]), came = {}
  const add = (letters, minutes, more) => runs.push({ ...flow(runs.length + 1, letters, more), minutes }) && runs.at(-1)
  const there = () => runs.filter(({ over }) => !over)
  const on = ({ phones }) => phones.map((phone) => phone.at(-1))
  for (let now = 0; now < 90; now += 0.5) {
    // A job that starts a test is over with it.
    for (const run of there()) run.over = run.lanes && (run.test?.over || run.started + run.minutes <= now)
    // As soon as one of these has its turn, the next one comes: tests, builds, and jobs that start a test.
    for (const [letters, minutes, starts] of [['a', 3], ['b', 4], ['', 5], ['', Infinity, 'a'], ['', Infinity, 'b']]) {
      const label = `flow ${letters}, starts ${starts}`
      if (!there().some((run) => !run.lanes && run.label === label)) add(letters, minutes, { label, starts })
    }
    if (now >= 5 && !came.c) Object.assign(came, { c: add('c', 2), d: add('d', 2), both: add('ce', 2) })
    for (const run of there()) if (run.lanes) for (const letter of on(run)) used.set(letter, now)
    const { starts } = look(there(), [...used].map(([letter, at]) => open(letter, now - at, { tested: true })), { jobs })
    for (const run of there()) {
      const job = !run.lanes && !(run.id in starts) && idleJob(there(), run)
      if (job) [job.parent, run.parent] = [run.id, null]
    }
    for (const [id, closes] of Object.entries(starts)) {
      const run = runs[id - 1]
      for (const letter of closes) assert.ok(used.delete(letter) && !there().some((other) => other.lanes && on(other).includes(letter)), `${letter} was in use`)
      Object.assign(run, { lanes: [0], started: now })
      for (const letter of on(run)) used.set(letter, now)
      if (run.starts) run.test = add(run.starts, 3, { parent: run.id })
    }
    assert.ok(used.size <= 2, `${[...used.keys()]} are open at ${now}`)
  }
  for (const [name, { started }] of Object.entries(came)) assert.ok(started < 40, `${name} came at minute 5 and started at ${started}`)
})

test('one that waits says for which simulators', () => {
  const says = (runs, id, simulators, limits = { limit: 2, jobs: 2 }) => waitsFor(runs, id, { ...limits, simulators, place: nextRuns(runs, { ...limits, simulators }).held.get(id) })
  const time = (ms) => new Date(ms).toTimeString().slice(0, 5)
  assert.equal(says([flow(1, 'a', running), flow(2, 'c')], 2, [open('a', 0), open('b', 0)]),
    `a place for its simulator, since 2 can be open at once here: Codync a (flow a runs), Codync b (used at ${time(NOW)}, can be shut down from ${time(NOW + 5 * MINUTE)})`)
  assert.equal(says([flow(2, 'c')], 2, [unknown('a'), { udid: 'x', name: 'iPhone 17', stays: true, spare: Infinity }, open('w', 0, { stays: true })]),
    "a place for its simulator, since 2 can be open at once here: Codync a (opened by an older checkout or past its scripts, so nobody knows when it was used), iPhone 17 (someone's own), Codync w (in a window)")
  const behind = 'flow c, which goes first and needs the place of its simulator'
  assert.equal(says([flow(1, 'a', running), flow(2, 'c'), flow(3, 'b')], 3, [open('a', 0), open('b', 0)], { limit: 2, jobs: 9 }), behind)
  // Its own is open, and is shut down this very moment for the one before it, or for one a job started later.
  assert.equal(says([flow(2, 'c'), flow(3, 'a')], 3, [open('a', 9)], { limit: 1, jobs: 2 }), behind)
  assert.equal(says([build(1, { lanes: [] }), flow(3, 'a'), flow(4, 'c', { parent: 1 })], 3, [open('a', 9)], { limit: 1, jobs: 2 }), behind)
})

test('what a job started goes on beside those that wait for their turn, but takes no place from them', () => {
  const [one, two, first] = [build(1, { lanes: [] }), build(3, { lanes: [] }), flow(2, 'c')]
  assert.deepEqual(look([one, first, two, flow(4, 'a', { parent: 3 })], [open('a', 0)]), { starts: { 4: '' }, waits: [] })
  assert.deepEqual(look([one, first, two, flow(4, 'd', { parent: 3 })], [open('a', 0)]), { starts: {}, waits: [4] })
  // It waits, so its job gives its place back, which the first was waiting for.
  assert.deepEqual(look([one, first, { ...two, parent: 4 }, flow(4, 'd')], [open('a', 0)]), { starts: { 2: '' }, waits: [] })
})

test('a job gives its place back while its test waits, unless it is a quiet one or has another test running', () => {
  const test = flow(2, 'a', { parent: 1 }), job = build(1, { lanes: [] })
  assert.equal(idleJob([job, test], test), job)
  assert.equal(idleJob([{ ...job, alone: 1 }, test], test), null)
  assert.equal(idleJob([job, test, flow(3, 'b', { parent: 1, ...running })], test), null)
  assert.equal(idleJob([job, flow(4, 'a')], flow(4, 'a')), null, 'no job started it')
})

test("while a job's own test waits for a place, others work in the one the job had, and the test takes both at once", () => {
  // Since the test began to wait, the job is in the place its test will have.
  const job = build(1, { lanes: [], parent: 5 }), test = flow(5, 'c'), busy = [open('a', 0), open('b', 0)], free = [open('a', 9), open('b', 0)]
  const other = build(2, { lanes: [] })
  assert.deepEqual(look([job, other, test, build(6)], busy), { starts: { 6: '' }, waits: [5] })
  assert.deepEqual(look([job, other, build(3, { lanes: [] }), test, build(6)], free), { starts: {}, waits: [] }, 'its turn is next, and nobody overtakes it')
  assert.deepEqual(look([job, other, build(3), test], free), { starts: { 5: 'a' }, waits: [] }, 'it goes first, as all that a job started')
  assert.deepEqual(look([job, other, { ...test, ...running }, build(6)], free), { starts: {}, waits: [] }, 'the two have one place')
})

/** A job that takes its turn, then runs the script it is given. */
const JOB = `import { spawnSync } from 'node:child_process'
const run = (args) => { process.exitCode = spawnSync(process.execPath, args, { cwd: '${root}', stdio: 'inherit' }).status }
run(['tools/work-queue.mjs', 'take', '--for', String(process.pid), '--label', 'a job'])
run(process.argv.slice(2))`

/** A Mac where one simulator may be open, with those of two sandboxes, shut down. Their names are no other test's: `ps` shows every process of this computer. */
function lab() {
  const own = randomUUID().slice(0, 8)
  const [a, b] = ['a', 'b'].map((letter) => ({ sandbox: `${letter}-${own}`, name: `Codync ${letter}-${own}`, serial: randomUUID().toUpperCase(), on: false }))
  const mac = computer({ ios: [a, b] })
  const env = { CODYNC_MAX_PHONES: '1' }
  const children = []
  after(() => children.forEach((child) => child.kill()))
  return {
    ...mac, a, b,
    /** Nobody has used it for so many minutes. */
    unused: (one, minutes) => mac.sql('UPDATE simulators SET used = ? WHERE udid = ?', Date.now() - minutes * MINUTE, one.serial),
    tool: (command, one) => mac.run('tools/ios-simulator.mjs', [command, one.sandbox], env),
    takesTurn: (label, ...ones) => mac.takesTurn(label, ones.map(({ serial }) => serial), env),
    /** `start` beside others; `inJob`: from a job that has its turn, as a command line with a build in it (run-long.py). */
    opens(one, extra, { inJob = false } = {}) {
      const start = ['tools/ios-simulator.mjs', 'start', one.sandbox], inside = join(mac.home, 'job.mjs')
      if (inJob) writeFileSync(inside, JOB)
      const [script, ...args] = inJob ? [inside, ...start] : start
      const job = mac.start(script, args, { ...env, ...extra })
      children.push(job.child)
      const says = (what) => until(() => job.said.stderr.includes(what), { timeout: 60_000, every: 50, what: `"${what}"` })
      return { ...job, says: (what) => says(what).catch((error) => { throw new Error(`${error.message} It said: ${job.said.stderr}`) }) }
    },
  }
}

describe('on a Mac with one place', { skip, concurrency: 4 }, () => {
  test('the one nobody uses is shut down before the other opens, and says for whom', () => {
    const mac = lab()
    mac.tool('start', mac.a)
    mac.unused(mac.a, 6)
    const { status, stderr } = mac.tool('start', mac.b)
    assert.deepEqual([status, mac.on('ios'), stderr], [0, [mac.b.name], ''])
    const { stderr: why } = mac.tool('serial', mac.a)
    assert.match(why, /^Codync a-\w+ was shut down at \d\d:\d\d, to make room for the boot of Codync b-\w+ \(.*\)\. `node tools\/ios-simulator\.mjs start a-\w+` opens it again/)
    assert.deepEqual([mac.row(mac.a).closer, mac.sql('SELECT * FROM runs')], [null, []])
  })

  test("it waits while a test is on it, in nobody's way, and goes once the test is over and nobody uses it", async () => {
    const mac = lab()
    mac.tool('start', mac.a)
    const end = mac.takesTurn('xcodebuild', mac.a)
    const waiting = mac.opens(mac.b)
    await waiting.says('This can take minutes.')
    assert.match(waiting.said.stderr, /^Waiting for a place for its simulator, since 1 can be open at once here: Codync a-\w+ \(xcodebuild \(.*\) runs\)\.\n.*`python3 tools\/run-long\.py --limit <seconds> -- '<command>'`/)
    assert.doesNotMatch(waiting.said.stderr, /CODYNC_/, 'nothing that would let an agent past the queue')
    // An older checkout reads this table alone, and lets no build past a run it sees waiting there.
    assert.equal(mac.sql('SELECT * FROM runs').length, 1)
    mac.takesTurn('a build')
    await end()
    const fails = (command) => join(mac.home, `${command}-fails`)
    writeFileSync(fails('list'), '...')
    await waiting.says(`${mac.a.name} (used at `)
    assert.deepEqual(mac.on('ios'), [mac.a.name])
    for (const command of ['ps', 'shutdown']) writeFileSync(fails(command), '.')
    mac.unused(mac.a, 2)
    assert.equal((await waiting.ended).status, 0)
    assert.deepEqual(mac.on('ios'), [mac.b.name])
    assert.equal(waiting.said.stderr.match(/This can take minutes/g).length, 1)
    for (const command of ['list', 'ps', 'shutdown']) assert.equal(readFileSync(fails(command), 'utf8'), '', `${command} failed meanwhile`)
  })

  test('a job whose own test waits for a simulator lets other work go on meanwhile', async () => {
    const mac = lab()
    mac.tool('start', mac.a)
    const end = mac.takesTurn('xcodebuild', mac.a)
    const job = mac.opens(mac.b, {}, { inJob: true })
    await job.says(`Waiting for a place for its simulator, since 1 can be open at once here: ${mac.a.name} (xcodebuild`)
    // Two heavy jobs run at once: one of the places was the job's.
    const endBuild = mac.takesTurn('a build')
    await end()
    mac.takesTurn('another build')
    mac.unused(mac.a, 2)
    // Its simulator could open now, and it waits for its turn as any other.
    await job.says('Waiting for its turn, 0 ahead of it: a build')
    assert.deepEqual(mac.on('ios'), [mac.a.name])
    await endBuild()
    assert.equal((await job.ended).status, 0)
    assert.deepEqual(mac.on('ios'), [mac.b.name])
  })

  test('one that somebody begins to use as it is about to be shut down stays open, for as long as any used by hand', async () => {
    const mac = lab()
    mac.tool('start', mac.a)
    const using = spawn('/bin/sh', ['-c', 'read _', 'spawn', mac.a.serial, 'log', 'show'], { argv0: 'simctl', stdio: ['pipe', 'ignore', 'ignore'] })
    mac.unused(mac.a, 6)
    const waiting = mac.opens(mac.b, { CODYNC_RUN: mac.home })
    // The queue's file says that nobody uses it, and only the look before the shutdown finds the command.
    await waiting.says(`${mac.a.name} (used at `)
    const { closer, closed, why } = mac.row(mac.a)
    assert.deepEqual([mac.on('ios'), closer, closed, why], [[mac.a.name], null, null, null])
    assert.doesNotMatch(waiting.said.stderr, /This can take minutes/, 'run-long.py runs it already')
    using.stdin.end()
    await once(using, 'close')
    mac.unused(mac.a, 6)
    assert.equal((await waiting.ended).status, 0)
    assert.deepEqual(mac.on('ios'), [mac.b.name])
  })
})
