// Checks tools/work-queue.mjs: whose turn it is, and many runs at once in processes of their own.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { after, test } from 'node:test'
import { phoneLimit } from './open-simulators.mjs'
import { until } from './until.mjs'
import { heavyLimit, nextRuns, takeTurn, waitsFor } from './work-queue.mjs'

const skip = process.platform === 'win32' && 'needs ps'
const dir = mkdtempSync(join(tmpdir(), 'work-queue-'))
after(() => rmSync(dir, { recursive: true }))

const run = (id, sandbox, phones, lanes = null) => ({ id, sandbox, phones, lanes, label: `${sandbox} (${phones})` })
/** Heavy work without phones; one that runs has `lanes`. */
const job = (id, { runs = false, ...more } = {}) => ({ id, sandbox: '', phones: [], label: `job ${id}`, lanes: runs ? [] : null, ...more })
const next = (runs, limit, jobs = Infinity) => [...nextRuns(runs, { limit, jobs }).next.keys()]

test('runs start in the order they came, as many as there is room for', () => {
  const waiting = [run(1, 'a', ['p1']), run(2, 'b', ['p2']), run(3, 'c', ['p3'])]
  assert.deepEqual(next(waiting, 2), [1, 2])
  assert.deepEqual(next([run(1, 'a', ['p1'], [0]), ...waiting.slice(1)], 2), [2])
  assert.deepEqual(next([run(1, 'a', ['p1'], [0]), run(2, 'b', ['p2'], [1]), waiting[2]], 2), [])
})

test('no two runs share a phone or a sandbox, and one that waits for its own holds nobody else up', () => {
  const busy = run(1, 'a', ['p1'], [0])
  assert.deepEqual(next([busy, run(2, 'a', ['p2']), run(3, 'b', ['p3'])], 3), [3], "the sandbox's host is in use")
  assert.deepEqual(next([busy, run(2, 'b', ['p1']), run(3, 'c', ['p3'])], 3), [3], 'the phone is')
  assert.deepEqual(next([busy, run(2, 'a', ['p2']), run(3, 'c', ['p2'])], 3), [], 'the third wants what the second waits for')
})

test('a run on two phones is not overtaken for good, and one past the limit goes by itself', () => {
  const one = run(1, 'a', ['p1'], [0])
  assert.deepEqual(next([one, run(2, 'b', ['p2', 'p3']), run(3, 'c', ['p4'])], 2), [])
  assert.deepEqual(next([run(2, 'b', ['p2', 'p3']), run(3, 'c', ['p4'])], 2), [2])
  assert.deepEqual(next([run(1, 'a', ['p1', 'p2', 'p3']), run(2, 'b', ['p4'])], 2), [1])
  assert.deepEqual(next([one, run(2, 'b', ['p2', 'p3', 'p4'])], 2), [])
  assert.deepEqual(next([run(1, 'a', ['p1', 'p2', 'p3'], [0, 1, 2]), job(2)], 2, 2), [2], 'a build needs no phone')
  assert.deepEqual(next([one, run(2, 'b', ['p1', 'p2']), run(3, 'c', ['p4'])], 2), [3], 'one that waits for a phone in use keeps no room from the next')
})

test('two heavy jobs run at once and a third waits, a flow run among them', () => {
  assert.deepEqual(next([job(1), job(2), job(3)], 3, 2), [1, 2])
  assert.deepEqual(next([job(1, { runs: true }), run(2, 'a', ['p1'], [0]), job(3), run(4, 'b', ['p2'])], 3, 2), [])
  assert.deepEqual(next([job(1, { runs: true }), job(2), run(3, 'a', ['p1'])], 3, 2), [2], 'in the order they came')
})

test('heavy work goes past a flow run that waits for phones, another flow run does not', () => {
  const runs = [run(1, 'a', ['p1', 'p2'], [0, 1]), run(2, 'b', ['p3', 'p4']), run(3, 'c', ['p5']), job(4)]
  assert.deepEqual(next(runs, 3, 2), [4])
})

test('a quiet run waits for all that runs, and holds everyone back until it is done', () => {
  const quiet = job(2, { alone: 1 })
  assert.deepEqual(next([job(1, { runs: true }), quiet, job(3), run(4, 'a', ['p1'])], 3, 2), [])
  assert.deepEqual(next([quiet, job(3)], 3, 2), [2])
  assert.deepEqual(next([{ ...quiet, lanes: [] }, job(3), run(4, 'a', ['p1'])], 3, 2), [])
})

test('what a job with a place starts runs in it, also past one that waits for the same phone', () => {
  const runs = [job(1, { runs: true, alone: 1 }), run(2, 'a', ['p1']), { ...run(3, 'b', ['p1']), parent: 1 }]
  assert.deepEqual(next(runs, 1, 2), [3])
  assert.deepEqual(next(runs.slice(1), 1, 2), [2], 'without that job it waits as any other')
  const [quiet, waiting, its] = runs
  assert.deepEqual(next([{ ...waiting, id: 1 }, { ...quiet, id: 2 }, { ...its, parent: 2 }], 1, 2), [3], 'nor does it wait for one that came before the job')
})

test('waiting heavy work says what for and how many are ahead', () => {
  const limits = { limit: 3, jobs: 2 }
  const two = [job(1, { runs: true }), job(2, { runs: true })]
  assert.equal(waitsFor([...two, job(3), job(4)], 4, limits), 'its turn, 1 ahead of it (job 3): job 1, job 2 still run, since 2 heavy jobs can run at once here')
  assert.equal(waitsFor([two[0], job(3, { alone: 1 })], 3, limits), 'its turn, 0 ahead of it: job 1 still runs, since it needs this computer to itself')
  assert.equal(waitsFor([job(1, { runs: true, alone: 1 }), job(3)], 3, limits), 'its turn, 0 ahead of it: job 1 still runs, which has this computer to itself')
  assert.equal(waitsFor([job(1), job(2)], 2, limits), 'its turn, 1 ahead of it (job 1)')
})

test('two heavy jobs at once here, no limit in CI', () => {
  assert.equal(heavyLimit({}), 2)
  assert.equal(heavyLimit({ CI: 'true' }), Infinity)
  assert.equal(heavyLimit({ CODYNC_HEAVY_JOBS: '1' }), 1)
})

test('a waiting run says what for', () => {
  const runs = [run(1, 'a', ['p1'], [0]), run(2, 'a', ['p2']), run(3, 'b', ['p3'])]
  assert.equal(waitsFor(runs, 2, { limit: 1, jobs: 2 }), 'another run of a (p1) to end')
  assert.equal(waitsFor([runs[0], runs[2]], 3, { limit: 1, jobs: 2 }), 'its turn, 0 ahead of it: a (p1) still runs, since 1 phone can run flows at once here')
})

test('the limit follows the memory, or what CODYNC_MAX_PHONES says', () => {
  const GiB = 2 ** 30
  assert.deepEqual([7, 16, 32, 64].map((memory) => phoneLimit(memory * GiB)), [1, 1, 2, 4])
  process.env.CODYNC_MAX_PHONES = '5'
  assert.equal(phoneLimit(7 * GiB), 5)
  delete process.env.CODYNC_MAX_PHONES
})

test('many runs at once: never more than the limit, nor two on a phone, a sandbox or a lane', { skip }, async () => {
  const file = join(dir, 'many.db')
  const log = join(dir, 'many.jsonl')
  const worker = join(dir, 'worker.mjs')
  writeFileSync(worker, `import { appendFileSync } from 'node:fs'
    import { takeTurn } from '${join(import.meta.dirname, 'work-queue.mjs')}'
    const [file, log, sandbox, phones] = process.argv.slice(2)
    const run = { sandbox, phones: phones.split(','), label: sandbox }
    const { lanes, leave } = await takeTurn(run, { file, limit: 3, jobs: Infinity, say: () => {} })
    const note = (event) => appendFileSync(log, JSON.stringify({ event, ...run, lanes }) + '\\n')
    note('start')
    // sleep-ok: how long this run holds its phones.
    setTimeout(() => { note('end'); leave() }, 400)`)
  const runs = Array.from({ length: 12 }, (_, i) => [`s${i % 5}`, i % 4 === 0 ? `ios${i % 5},and${i % 5}` : `ios${i % 5}`])
  const codes = await Promise.all(runs.map(([sandbox, phones]) => new Promise((done) => {
    spawn(process.execPath, [worker, file, log, sandbox, phones], { stdio: 'inherit' }).once('close', done)
  })))
  assert.deepEqual(new Set(codes), new Set([0]))
  let on = []
  for (const line of readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l))) {
    on = line.event === 'start' ? [...on, line] : on.filter((r) => JSON.stringify(r.lanes) !== JSON.stringify(line.lanes))
    const phones = on.flatMap((r) => r.phones)
    assert.ok(phones.length <= 3, `${phones} at once`)
    for (const list of [phones, on.map((r) => r.sandbox), on.flatMap((r) => r.lanes)]) assert.equal(new Set(list).size, list.length, `${list}`)
  }
  assert.deepEqual(on, [])
  assert.equal(new DatabaseSync(file).prepare('SELECT count(*) n FROM runs').get().n, 0, 'every run took itself out')
})

test('an entry is dropped once its process is gone, a later one with its pid included', { skip }, async () => {
  const file = join(dir, 'gone.db')
  const mine = { sandbox: 'a', phones: ['p1'], label: 'mine' }
  ;(await takeTurn({ ...mine, sandbox: 'z' }, { file })).leave()
  const db = new DatabaseSync(file)
  const leftBy = (pid, started) => db.prepare("INSERT INTO runs (pid, started, sandbox, phones, label, lanes) VALUES (?, ?, 'a', '[\"p1\"]', 'left', '[0]')").run(pid, started)
  // This process's own pid, but from an hour before it started.
  leftBy(process.pid, performance.timeOrigin - 3_600_000)
  leftBy(999_999_999, Date.now())
  const { lanes, leave } = await takeTurn(mine, { file, limit: 1 })
  assert.deepEqual(lanes, [0])
  leave()
  // One whose process still runs stays, however long its Node took to come up.
  const other = spawn('/bin/sleep', ['60'])
  after(() => other.kill())
  leftBy(other.pid, Date.now() + 60_000)
  const said = []
  await assert.rejects(takeTurn(mine, { file, limit: 1, say: (line) => said.push(line), signal: AbortSignal.timeout(300) }), { name: 'TimeoutError' })
  assert.deepEqual(said, ['Waiting for another run of left to end.'])
  // It waited for a phone, so it wasn't among those that wait for their turn.
  assert.equal(db.prepare('SELECT count(*) n FROM (SELECT id FROM runs UNION ALL SELECT id FROM held)').get().n, 1, 'a run that stops waiting takes itself out')
})

/** Starts a script of this repository on a home folder of its own, as on a computer that isn't CI's. */
function computer() {
  const home = mkdtempSync(join(dir, 'home-'))
  const env = { ...process.env, HOME: home, CI: '', CODYNC_HEAVY_JOBS: '' }
  return {
    home, env,
    start(command, args, options) {
      const child = spawn(command, args, { env, stdio: ['ignore', 'pipe', 'pipe'], ...options })
      const job = { child, said: '', ended: new Promise((done) => { child.once('close', done) }) }
      for (const out of [child.stdout, child.stderr]) out.on('data', (data) => { job.said += data })
      return job
    },
    /** A process that takes a turn, says so, and keeps its place until it is killed. */
    hold(...options) {
      return this.start('/bin/sh', ['-c', `"$0" --disable-warning=ExperimentalWarning "$@" --for $$ && echo started && exec sleep 300`, process.execPath, queue, 'take', '--label', 'work', ...options])
    },
  }
}
const queue = join(import.meta.dirname, 'work-queue.mjs')
const says = (job, what) => until(() => job.said.includes(what), { timeout: 60_000, what: `"${what}", not: ${job.said}` })

test('a third job starts once one is killed, and a quiet one once it is alone', { skip }, async () => {
  const mac = computer()
  const first = mac.hold(), second = mac.hold()
  await Promise.all([says(first, 'started'), says(second, 'started')])
  const quiet = mac.hold('--alone')
  await says(quiet, 'Waiting for its turn, 0 ahead of it')
  const last = mac.hold()
  await says(last, 'Waiting for its turn, 1 ahead of it')
  first.child.kill('SIGKILL')
  await says(quiet, 'since it needs this computer to itself')
  second.child.kill('SIGKILL')
  await says(quiet, 'started')
  await says(last, 'which has this computer to itself')
  assert.ok(!last.said.includes('started'))
  quiet.child.kill('SIGKILL')
  await says(last, 'started')
  last.child.kill('SIGKILL')
})

test('a build waits for its turn and a question about the project does not', { skip }, async () => {
  const mac = computer()
  const bin = join(mac.home, 'bin')
  mkdirSync(bin)
  for (const name of ['xcodebuild', 'python3']) writeFileSync(join(bin, name), '#!/bin/sh\necho "$1" ran\n', { mode: 0o755 })
  mac.env.PATH = `${bin}:${process.env.PATH}`
  const holders = [mac.hold(), mac.hold()]
  await Promise.all(holders.map((holder) => says(holder, 'started')))
  const script = join(import.meta.dirname, 'xcodebuild.sh')
  const question = mac.start('/bin/sh', [script, '-list'])
  assert.equal(await question.ended, 0)
  assert.match(question.said, /-list ran/)
  const build = mac.start('/bin/sh', [script, 'build'])
  await says(build, 'Waiting for its turn')
  assert.doesNotMatch(build.said, /build ran/)
  holders[0].child.kill('SIGKILL')
  assert.equal(await build.ended, 0)
  assert.match(build.said, /build ran/)
  holders[1].child.kill('SIGKILL')
})

test('a queue an older checkout made goes on working, for it too', { skip }, async () => {
  const file = join(dir, 'older.db')
  const db = new DatabaseSync(file)
  db.exec(`CREATE TABLE runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started REAL NOT NULL,
    sandbox TEXT NOT NULL, phones TEXT NOT NULL, label TEXT NOT NULL, lanes TEXT) STRICT`)
  // Its second table came with the shutdown of idle simulators, before they had places.
  db.exec(`CREATE TABLE simulators (udid TEXT PRIMARY KEY, name TEXT NOT NULL, used REAL NOT NULL, shown INTEGER NOT NULL DEFAULT 0,
    watcher INTEGER, watcher_started REAL, closer INTEGER, closer_started REAL, closed REAL, why TEXT) STRICT`)
  const opened = () => db.prepare("INSERT INTO simulators (udid, name, used, shown) VALUES ('U', 'Codync a', 1, 0) ON CONFLICT DO UPDATE SET used = excluded.used, closed = NULL").run()
  opened()
  const add = () => db.prepare("INSERT INTO runs (pid, started, sandbox, phones, label, lanes) VALUES (?, ?, 'a', '[\"p1\"]', 'older', '[0]')").run(process.ppid, Date.now())
  add()
  const { lanes, leave } = await takeTurn({ sandbox: 'b', phones: ['p2'], label: 'newer' }, { file, limit: 2, jobs: 2 })
  assert.equal(lanes.length, 1)
  add()
  opened()
  leave()
  assert.equal(db.prepare('SELECT count(*) n FROM runs').get().n, 2)
  assert.equal(db.prepare('SELECT tested FROM simulators').get().tested, 0)
})
