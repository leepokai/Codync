// The SQLite file this computer's checkouts share: whose turn it is (work-queue.mjs) and when each simulator was last used
// (open-simulators.mjs). The system gives its lock back however a process dies, and what a killed process left in it goes
// when the next one looks, since that process is gone. Checkouts of other commits use the file at the same time, so a
// change adds a table, or a column with a default, and nothing else.
import { spawnSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { maestroCache } from './maestro-install.mjs'

export const queueFile = () => join(maestroCache(), 'queue.db')

/** What the queue keeps of a run, beside its id. */
const RUN = 'pid, started, sandbox, phones, label, lanes, alone, parent'

/** `work` with the file to itself: another process looking meanwhile waits for it. */
export function alone(db, work) {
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

/** Opens the file, made first when missing. */
export function open(file = queueFile()) {
  mkdirSync(dirname(file), { recursive: true })
  // Loaded here and not above: Node 22 prints a warning as it loads it, and most who import this never open the file.
  const { DatabaseSync } = process.getBuiltinModule('node:sqlite')
  const db = new DatabaseSync(file)
  db.exec('PRAGMA busy_timeout = 30000')
  db.exec(`CREATE TABLE IF NOT EXISTS runs (id INTEGER PRIMARY KEY AUTOINCREMENT, pid INTEGER NOT NULL, started REAL NOT NULL,
    sandbox TEXT NOT NULL, phones TEXT NOT NULL, label TEXT NOT NULL, lanes TEXT) STRICT`)
  // The runs that wait for phones and not for their turn; `place`: for a simulator's place, or behind one that does. An older
  // checkout knows of no such wait and would let no work past them, so they aren't in its table.
  db.exec(`CREATE TABLE IF NOT EXISTS held (id INTEGER PRIMARY KEY, pid INTEGER NOT NULL, started REAL NOT NULL,
    sandbox TEXT NOT NULL, phones TEXT NOT NULL, label TEXT NOT NULL, lanes TEXT, alone INTEGER NOT NULL, parent INTEGER,
    place INTEGER NOT NULL DEFAULT 0) STRICT`)
  db.exec(`CREATE TABLE IF NOT EXISTS simulators (udid TEXT PRIMARY KEY, name TEXT NOT NULL, used REAL NOT NULL,
    shown INTEGER NOT NULL DEFAULT 0, watcher INTEGER, watcher_started REAL, closer INTEGER, closer_started REAL,
    closed REAL, why TEXT) STRICT`)
  // A checkout from before these columns made the table, and goes on using it beside this one.
  alone(db, () => {
    for (const [table, column, type] of [['runs', 'alone', 'INTEGER NOT NULL DEFAULT 0'], ['runs', 'parent', 'INTEGER'], ['simulators', 'idle', 'REAL'],
      ['simulators', 'tested', 'INTEGER NOT NULL DEFAULT 0']]) {
      const has = db.prepare('SELECT 1 FROM pragma_table_info(?) WHERE name = ?').get(table, column)
      if (!has) db.exec(`ALTER TABLE ${table} ADD COLUMN ${column} ${type}`)
    }
  })
  return db
}

/** What `work` makes of the file, opened for it alone. */
export function once(work) {
  const db = open()
  try {
    return alone(db, () => work(db))
  } finally {
    db.close()
  }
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
 * Whether the process that has this pid started after `started`, when the one meant was running: pids come round again. One
 * that started well before it is the one meant: on a busy computer Node comes up a while after its process starts.
 */
function someoneElse({ pid, started }) {
  const ps = spawnSync('ps', ['-o', 'lstart=', '-p', String(pid)], { encoding: 'utf8', env: { ...process.env, LC_ALL: 'C' } })
  return ps.status === 0 && Date.parse(ps.stdout.trim()) - started > 10_000
}

/** Whether the process that had this pid at `started` is gone. */
export const isGone = ({ pid, started }) => !exists(pid) || someoneElse({ pid, started })

const readRuns = (db) => db.prepare(`SELECT id, ${RUN}, 0 place FROM runs UNION ALL SELECT id, ${RUN}, place FROM held ORDER BY id`).all()
  .map((run) => ({ ...run, phones: JSON.parse(run.phones), lanes: JSON.parse(run.lanes) }))

/** Puts a waiting run among those that wait for phones, for a simulator's `place` or not, or, with none given, back among those that wait for their turn. */
export function hold(db, id, place) {
  const [from, to] = place === undefined ? ['held', 'runs'] : ['runs', 'held']
  db.prepare(`INSERT INTO ${to} (id, ${RUN}) SELECT id, ${RUN} FROM ${from} WHERE id = ?`).run(id)
  db.prepare(`DELETE FROM ${from} WHERE id = ?`).run(id)
  db.prepare('UPDATE held SET place = ? WHERE id = ?').run(Number(place ?? 0), id)
}

/** Has a job run in the place of what it started, a run that waits, which from now on runs in no other's. */
export function nest(db, job, run) {
  db.prepare('UPDATE runs SET parent = ? WHERE id = ?').run(run.id, job.id)
  for (const table of ['runs', 'held']) db.prepare(`UPDATE ${table} SET parent = NULL WHERE id = ?`).run(run.id)
}

/** Takes a run out of the queue. */
export const drop = (db, id) => ['runs', 'held'].forEach((table) => db.prepare(`DELETE FROM ${table} WHERE id = ?`).run(id))

/** Finds the runs whose process is gone. It starts a `ps` once for each run and not at every look. */
export function goneFinder() {
  const known = new Set()
  return (run) => {
    if (known.has(run.id) ? !exists(run.pid) : isGone(run)) return true
    known.add(run.id)
    return false
  }
}

/** The runs there are now: the entries of processes that are gone are taken out. */
export const cleanRuns = (db, gone) => readRuns(db).filter((run) => {
  if (!gone(run)) return true
  drop(db, run.id)
  return false
})
