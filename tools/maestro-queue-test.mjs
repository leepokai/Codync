// Checks tools/maestro-queue.mjs: whose turn it is, and many runs at once in processes of their own.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { appendFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { after, test } from 'node:test'
import { nextRuns, phoneLimit, takeTurn, waitsFor } from './maestro-queue.mjs'

const skip = process.platform === 'win32' && 'needs ps'
const dir = mkdtempSync(join(tmpdir(), 'maestro-queue-'))
after(() => rmSync(dir, { recursive: true }))

const run = (id, sandbox, phones, lanes = null) => ({ id, sandbox, phones, lanes, label: `${sandbox} (${phones})` })

test('runs start in the order they came, as many as there is room for', () => {
  const waiting = [run(1, 'a', ['p1']), run(2, 'b', ['p2']), run(3, 'c', ['p3'])]
  assert.deepEqual(nextRuns(waiting, 2), [1, 2])
  assert.deepEqual(nextRuns([run(1, 'a', ['p1'], [0]), ...waiting.slice(1)], 2), [2])
  assert.deepEqual(nextRuns([run(1, 'a', ['p1'], [0]), run(2, 'b', ['p2'], [1]), waiting[2]], 2), [])
})

test('no two runs share a phone or a sandbox, and one that waits for its own holds nobody else up', () => {
  const busy = run(1, 'a', ['p1'], [0])
  assert.deepEqual(nextRuns([busy, run(2, 'a', ['p2']), run(3, 'b', ['p3'])], 3), [3], "the sandbox's host is in use")
  assert.deepEqual(nextRuns([busy, run(2, 'b', ['p1']), run(3, 'c', ['p3'])], 3), [3], 'the phone is')
  assert.deepEqual(nextRuns([busy, run(2, 'a', ['p2']), run(3, 'c', ['p2'])], 3), [], 'the third wants what the second waits for')
})

test('a run on two phones is not overtaken for good, and one past the limit goes by itself', () => {
  const one = run(1, 'a', ['p1'], [0])
  assert.deepEqual(nextRuns([one, run(2, 'b', ['p2', 'p3']), run(3, 'c', ['p4'])], 2), [])
  assert.deepEqual(nextRuns([run(2, 'b', ['p2', 'p3']), run(3, 'c', ['p4'])], 2), [2])
  assert.deepEqual(nextRuns([run(1, 'a', ['p1', 'p2', 'p3']), run(2, 'b', ['p4'])], 2), [1])
  assert.deepEqual(nextRuns([one, run(2, 'b', ['p2', 'p3', 'p4'])], 2), [])
})

test('a waiting run says what for', () => {
  const runs = [run(1, 'a', ['p1'], [0]), run(2, 'a', ['p2']), run(3, 'b', ['p3'])]
  assert.equal(waitsFor(runs, 2, 1), 'another run of a (p1) to end')
  assert.equal(waitsFor([runs[0], runs[2]], 3, 1), 'room: a (p1) is first, and 1 phone can run flows at once here')
})

test('the limit follows the computer, or what CODYNC_MAX_PHONES says', () => {
  const GiB = 2 ** 30
  assert.equal(phoneLimit(2, 7 * GiB), 1)
  process.env.CODYNC_MAX_PHONES = '5'
  assert.equal(phoneLimit(2, 7 * GiB), 5)
  delete process.env.CODYNC_MAX_PHONES
})

test('many runs at once: never more than the limit, nor two on a phone, a sandbox or a lane', { skip }, async () => {
  const file = join(dir, 'many.db')
  const log = join(dir, 'many.jsonl')
  const worker = join(dir, 'worker.mjs')
  writeFileSync(worker, `import { appendFileSync } from 'node:fs'
    import { takeTurn } from '${join(import.meta.dirname, 'maestro-queue.mjs')}'
    const [file, log, sandbox, phones] = process.argv.slice(2)
    const run = { sandbox, phones: phones.split(','), label: sandbox }
    const { lanes, leave } = await takeTurn(run, { file, limit: () => 3, say: () => {} })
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
  const { lanes, leave } = await takeTurn(mine, { file, limit: () => 1 })
  assert.deepEqual(lanes, [0])
  leave()
  // One whose process still runs stays.
  leftBy(process.ppid, 0)
  db.prepare('UPDATE runs SET pid = ?, started = ?').run(process.pid, performance.timeOrigin)
  const said = []
  await assert.rejects(takeTurn(mine, { file, limit: () => 1, say: (line) => said.push(line), signal: AbortSignal.timeout(300) }), { name: 'TimeoutError' })
  assert.deepEqual(said, ['Waiting for another run of left to end.'])
  assert.equal(db.prepare('SELECT count(*) n FROM runs').get().n, 1, 'a run that stops waiting takes itself out')
})
