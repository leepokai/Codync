// Whose turn it is on this computer's phones (docs/guides/test-stack/maestro.md#several-runs-at-once). A flow run takes a place
// in the queue and starts once no other run is on its phones or its sandbox's host, and the computer has room for its
// phones beside those already in use. Runs start in the order they came, except past one that waits for a phone or host
// of its own.
//
// The queue is a SQLite file, whose lock the system gives back however a process dies. A run takes its entry out when it
// ends; a killed one's goes when the next run looks, since its process is gone.
import { spawnSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { availableParallelism, totalmem } from 'node:os'
import { dirname, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as pause } from 'node:timers/promises'
import { maestroCache } from './maestro-install.mjs'

const LOOK_EVERY = 1_000

/** How many phones run flows at once here (measured: docs/guides/test-stack/maestro.md#several-runs-at-once); CODYNC_MAX_PHONES sets another number. */
export function phoneLimit(cores = availableParallelism(), memory = totalmem()) {
  const asked = Number(process.env.CODYNC_MAX_PHONES)
  return asked >= 1 ? Math.floor(asked) : Math.max(1, Math.min(Math.floor(cores / 3), Math.floor(memory / 2 ** 30 / 8)))
}

/**
 * The ids of the waiting runs that may start now, of `runs` in the order they came: {id, sandbox, phones, lanes}, with
 * `lanes` null while a run waits.
 */
export function nextRuns(runs, limit) {
  const uses = (run) => [`sandbox ${run.sandbox}`, ...run.phones]
  const running = runs.filter((run) => run.lanes)
  const taken = new Set(running.flatMap(uses))
  let room = limit - running.flatMap((run) => run.phones).length
  const next = []
  for (const run of runs.filter((r) => !r.lanes)) {
    const blocked = uses(run).some((use) => taken.has(use))
    // Whoever comes later for the same phone or host waits for this run too.
    for (const use of uses(run)) taken.add(use)
    if (blocked) continue
    // Nobody overtakes a run that waits for room, or one on two phones might never find both; one on more phones than
    // the limit has the computer to itself.
    if (run.phones.length > room && room < limit) break
    room -= run.phones.length
    next.push(run.id)
  }
  return next
}

/** What run `id` waits for, in words. */
export function waitsFor(runs, id, limit) {
  const mine = runs.find((run) => run.id === id)
  const before = runs.filter((run) => run.lanes || run.id < id)
  const same = before.find((run) => run.sandbox === mine.sandbox || run.phones.some((phone) => mine.phones.includes(phone)))
  if (same) return `another run of ${same.label} to end`
  return `room: ${before.map((run) => run.label).join(', ')} ${before.length === 1 ? 'is' : 'are'} first, and ${limit} phone${limit === 1 ? '' : 's'} can run flows at once here`
}

/** The lowest `count` numbers no run in `runs` holds: what sets apart the ports of runs side by side. */
function freeLanes(runs, count) {
  const held = new Set(runs.flatMap((run) => run.lanes ?? []))
  const lanes = []
  for (let lane = 0; lanes.length < count; lane += 1) if (!held.has(lane)) lanes.push(lane)
  return lanes
}

/** Whether a process has this pid. */
function exists(pid) {
  try {
    process.kill(pid, 0)
    return true
  } catch (error) {
    // EPERM: another user's.
    return error.code === 'EPERM'
  }
}

/**
 * Whether the process that has the run's pid started after the run: pids come round again. One that started well before
 * it is the run's own: on a busy computer Node comes up a while after its process starts.
 */
function someoneElse({ pid, started }) {
  const ps = spawnSync('ps', ['-o', 'lstart=', '-p', String(pid)], { encoding: 'utf8', env: { ...process.env, LC_ALL: 'C' } })
  return ps.status === 0 && Date.parse(ps.stdout.trim()) - started > 10_000
}

/** `work` with the queue to itself: another process looking meanwhile waits for it. */
function alone(db, work) {
  db.exec('BEGIN IMMEDIATE')
  try {
    const result = work()
    db.exec('COMMIT')
    return result
  } catch (error) {
    db.exec('ROLLBACK')
    throw error
  }
}

function open(file) {
  mkdirSync(dirname(file), { recursive: true })
  const db = new DatabaseSync(file)
  db.exec('PRAGMA busy_timeout = 30000')
  db.exec(`CREATE TABLE IF NOT EXISTS runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started REAL NOT NULL,
    sandbox TEXT NOT NULL, phones TEXT NOT NULL, label TEXT NOT NULL, lanes TEXT) STRICT`)
  return db
}

const readRuns = (db) => db.prepare('SELECT * FROM runs ORDER BY id').all()
  .map((run) => ({ ...run, phones: JSON.parse(run.phones), lanes: JSON.parse(run.lanes) }))

/**
 * Waits until this run may use `phones` (their serials) and `sandbox`'s host; `label` names it to the runs that wait for
 * it. Resolves to its `lanes`, a number per phone that no run beside it has, and `leave`, which gives its place back.
 */
export async function takeTurn({ sandbox, phones, label }, { limit = phoneLimit(), file = join(maestroCache(), 'queue.db'), signal, say = console.log } = {}) {
  const db = open(file)
  const id = Number(db.prepare('INSERT INTO runs (pid, started, sandbox, phones, label) VALUES (?, ?, ?, ?, ?)')
    .run(process.pid, performance.timeOrigin, sandbox, JSON.stringify(phones), label).lastInsertRowid)
  const leave = () => {
    db.prepare('DELETE FROM runs WHERE id = ?').run(id)
    db.close()
  }
  // The runs seen to be who they say, so a waiting run starts a `ps` once for each and not at every look.
  const known = new Set([id])
  const gone = (run) => {
    if (!exists(run.pid) || (!known.has(run.id) && someoneElse(run))) return true
    known.add(run.id)
    return false
  }
  const look = () => alone(db, () => {
    const runs = readRuns(db).filter((run) => {
      if (!gone(run)) return true
      db.prepare('DELETE FROM runs WHERE id = ?').run(run.id)
      return false
    })
    if (!nextRuns(runs, limit).includes(id)) return { waiting: waitsFor(runs, id, limit) }
    const lanes = freeLanes(runs, phones.length)
    db.prepare('UPDATE runs SET lanes = ? WHERE id = ?').run(JSON.stringify(lanes), id)
    return { lanes }
  })
  try {
    for (let told; ;) {
      signal?.throwIfAborted()
      const { lanes, waiting } = look()
      if (lanes) return { lanes, leave }
      if (waiting !== told) say(`Waiting for ${(told = waiting)}.`)
      // sleep-ok: how often a waiting run looks again; another process's end gives no event here.
      await pause(LOOK_EVERY, undefined, { signal }).catch(() => signal.throwIfAborted())
    }
  } catch (error) {
    leave()
    throw error
  }
}
