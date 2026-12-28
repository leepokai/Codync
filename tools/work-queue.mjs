#!/usr/bin/env node
// Whose turn it is on this computer (docs/guides/working-together.md#heavy-work-takes-turns). Heavy work (a host or app
// build, the host's tests, a phone's boot, a flow run) takes a place in the queue and starts once fewer than `HEAVY_JOBS`
// others run. A flow run also waits until nobody is on its phones or its sandbox's host and there is room for its phones
// (docs/guides/test-stack/maestro.md#several-runs-at-once). Work starts in the order it came, except past a flow run that waits
// for phones. A quiet run (`alone`, a measurement) has the computer to itself: it waits for all that runs, and nothing
// starts before it is done. What a job with a place starts itself runs in that place. In CI only the phones count.
//
//   node tools/work-queue.mjs                                         what runs and what waits
//   node tools/work-queue.mjs take --for <pid> --label <what> [--alone]
//                                    returns once that process may start; its place is free again when it ends
//
// The queue is a SQLite file, whose lock the system gives back however a process dies. A run takes its entry out when it
// ends; a killed one's goes when the next run looks, since its process is gone.
import { spawnSync } from 'node:child_process'
import { mkdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { availableParallelism, totalmem } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as pause } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { maestroCache } from './maestro-install.mjs'

const LOOK_EVERY = 1_000
/** How much heavy work one computer does at once. */
const HEAVY_JOBS = 2

const queueFile = () => join(maestroCache(), 'queue.db')
/** `HEAVY_JOBS`, or what CODYNC_HEAVY_JOBS says; a CI runner does one job's work and has no one to share with. */
export const heavyLimit = (env = process.env) => Number(env.CODYNC_HEAVY_JOBS) || (env.CI ? Infinity : HEAVY_JOBS)

/** How many phones run flows at once here (measured: docs/guides/test-stack/maestro.md#several-runs-at-once); CODYNC_MAX_PHONES sets another number. */
export function phoneLimit(cores = availableParallelism(), memory = totalmem()) {
  const asked = Number(process.env.CODYNC_MAX_PHONES)
  return asked >= 1 ? Math.floor(asked) : Math.max(1, Math.min(Math.floor(cores / 3), Math.floor(memory / 2 ** 30 / 8)))
}

/** Whether `run` was started by one that has a place, and so runs in it. */
const isInside = (runs, run) => runs.some((other) => other.id === run.parent)

/**
 * The ids of the waiting runs that may start now, of `runs` in the order they came: {id, sandbox, phones, alone, parent,
 * lanes}, with `lanes` null while a run waits. `limit` is the most phones and `jobs` the most heavy work at once.
 */
export function nextRuns(runs, { limit, jobs }) {
  const uses = (run) => [...(run.sandbox ? [`sandbox ${run.sandbox}`] : []), ...run.phones]
  const inside = (run) => isInside(runs, run)
  const running = runs.filter((run) => run.lanes)
  const waiting = runs.filter((run) => !run.lanes)
  const taken = new Set(running.flatMap(uses))
  let room = limit - running.flatMap((run) => run.phones).length
  let busy = running.filter((run) => !inside(run)).length
  let quiet = running.some((run) => run.alone)
  const next = []
  // One inside a place goes first: whoever came before it may be waiting for that very place.
  for (const run of [...waiting.filter(inside), ...waiting.filter((r) => !inside(r))]) {
    const own = !inside(run)
    // Nobody overtakes one that waits for a place or for quiet, or it might never come.
    if (own && (quiet || busy >= jobs || (run.alone && busy > 0))) break
    const blocked = uses(run).some((use) => taken.has(use))
    // Whoever comes later for the same phone or host waits for this run too.
    for (const use of uses(run)) taken.add(use)
    if (blocked) continue
    // Nor does another on phones overtake one that waits for room, or one on two phones might never find both; one on
    // more phones than the limit has them all to itself.
    if (run.phones.length > room && room < limit) {
      room = 0
      continue
    }
    room -= run.phones.length
    if (own) busy += 1
    if (run.alone) quiet = true
    next.push(run.id)
  }
  return next
}

const labels = (runs) => runs.map((run) => run.label).join(', ')

/** What run `id` waits for, in words. */
export function waitsFor(runs, id, { limit, jobs }) {
  const mine = runs.find((run) => run.id === id)
  const before = runs.filter((run) => run !== mine && (run.lanes || run.id < id))
  const same = before.find((run) => (mine.sandbox && run.sandbox === mine.sandbox) || run.phones.some((phone) => mine.phones.includes(phone)))
  if (same) return `another run of ${same.label} to end`
  const others = before.filter((run) => !isInside(runs, run))
  const running = others.filter((run) => run.lanes), ahead = others.filter((run) => !run.lanes)
  const quiet = running.find((run) => run.alone)
  const why = quiet ? 'which has this computer to itself'
    : mine.alone ? 'since it needs this computer to itself'
      : running.length < jobs && mine.phones.length ? `since ${limit} phone${limit === 1 ? '' : 's'} can run flows at once here`
        : `since ${jobs} heavy job${jobs === 1 ? '' : 's'} can run at once here`
  const turn = `its turn, ${ahead.length} ahead of it${ahead.length ? ` (${labels(ahead)})` : ''}`
  return running.length ? `${turn}: ${labels(running)} still run${running.length === 1 ? 's' : ''}, ${why}` : turn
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

/** `pid` and the processes it descends from. */
function lineage(pid) {
  const parents = new Map(spawnSync('ps', ['-Ao', 'pid=,ppid='], { encoding: 'utf8', maxBuffer: 1 << 26 }).stdout?.trim().split('\n').map((line) => line.trim().split(/\s+/).map(Number)))
  const line = [pid]
  while (parents.get(line.at(-1)) > 1) line.push(parents.get(line.at(-1)))
  return line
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
  // A checkout from before these columns made the table, and goes on using it beside this one.
  alone(db, () => {
    const has = db.prepare("SELECT name FROM pragma_table_info('runs')").all().map(({ name }) => name)
    if (!has.includes('alone')) db.exec('ALTER TABLE runs ADD COLUMN alone INTEGER NOT NULL DEFAULT 0')
    if (!has.includes('parent')) db.exec('ALTER TABLE runs ADD COLUMN parent INTEGER')
  })
  return db
}

const readRuns = (db) => db.prepare('SELECT * FROM runs ORDER BY id').all()
  .map((run) => ({ ...run, phones: JSON.parse(run.phones), lanes: JSON.parse(run.lanes) }))

/** Finds the runs whose process is gone. It starts a `ps` once for each run and not at every look. */
function goneFinder() {
  const known = new Set()
  return (run) => {
    if (!exists(run.pid) || (!known.has(run.id) && someoneElse(run))) return true
    known.add(run.id)
    return false
  }
}

/** The queue as it is now: the entries of processes that are gone are taken out. */
const cleanRuns = (db, gone) => readRuns(db).filter((run) => {
  if (!gone(run)) return true
  db.prepare('DELETE FROM runs WHERE id = ?').run(run.id)
  return false
})

/** Tells the `tools/run-long.py` this runs under, if any, what it waits for (none: it waits no more), so that the wait
 * counts toward no limit. */
function tellRun(waiting) {
  const folder = process.env.CODYNC_RUN
  if (!folder) return
  const file = join(folder, `queued-${process.pid}`)
  try {
    if (waiting) writeFileSync(file, `Waiting for ${waiting}.`)
    else rmSync(file, { force: true })
  } catch (error) {
    // The run's folder is gone: this outlived it, so nobody waits for the answer.
    if (error.code !== 'ENOENT') throw error
  }
}

/**
 * Waits until process `pid` may do heavy work called `label`, on `phones` (their serials) and `sandbox`'s host when it
 * runs flows, and `alone` when it needs the computer to itself. Resolves to its `lanes`, a number per phone that no run
 * beside it has, and `leave`, which gives its place back.
 */
export async function takeTurn({ sandbox = '', phones = [], label, alone: quiet = false, pid = process.pid }, { limit = phoneLimit(), jobs = heavyLimit(), file = queueFile(), signal, say = console.log } = {}) {
  const db = open(file)
  const gone = goneFinder()
  // Another process is already running: from now on its pid is its own.
  const started = pid === process.pid ? performance.timeOrigin : Date.now()
  const line = lineage(pid)
  const id = alone(db, () => {
    const parent = cleanRuns(db, gone).find((run) => run.lanes && line.includes(run.pid))
    if (parent && !phones.length) return null
    return Number(db.prepare('INSERT INTO runs (pid, started, sandbox, phones, label, alone, parent) VALUES (?, ?, ?, ?, ?, ?, ?)')
      .run(pid, started, sandbox, JSON.stringify(phones), label, Number(quiet), parent?.id ?? null).lastInsertRowid)
  })
  if (id === null) {
    db.close()
    return { lanes: [], leave: () => {} }
  }
  const leave = () => {
    db.prepare('DELETE FROM runs WHERE id = ?').run(id)
    db.close()
  }
  const look = () => alone(db, () => {
    const runs = cleanRuns(db, gone)
    if (!runs.some((run) => run.id === id)) throw new Error(`${label} ended while it waited for its turn.`)
    if (!nextRuns(runs, { limit, jobs }).includes(id)) return { waiting: waitsFor(runs, id, { limit, jobs }) }
    const lanes = freeLanes(runs, phones.length)
    db.prepare('UPDATE runs SET lanes = ? WHERE id = ?').run(JSON.stringify(lanes), id)
    return { lanes }
  })
  try {
    for (let told; ;) {
      signal?.throwIfAborted()
      const { lanes, waiting } = look()
      if (lanes) return { lanes, leave }
      if (waiting !== told) {
        say(`Waiting for ${(told = waiting)}.`)
        tellRun(waiting)
      }
      // sleep-ok: how often a waiting run looks again; another process's end gives no event here.
      await pause(LOOK_EVERY, undefined, { signal }).catch(() => signal.throwIfAborted())
    }
  } catch (error) {
    leave()
    throw error
  } finally {
    tellRun(null)
  }
}

/** The checkout this was started in, as the others know it: its branch, else its folder. */
function checkout() {
  const { stdout } = spawnSync('git', ['branch', '--show-current'], { encoding: 'utf8' })
  return stdout?.trim() || basename(process.cwd())
}

/** A turn for heavy work that isn't a flow run: `what` it is. What it waits for goes to stderr; `signal` ends the wait. */
export async function takeHeavyTurn(what, { pid, alone: quiet, signal } = {}) {
  if (heavyLimit() === Infinity) return { leave: () => {} }
  return takeTurn({ label: `${what} (${checkout()})`, pid, alone: quiet }, { signal, say: console.error })
}

function show() {
  const db = open(queueFile())
  const runs = alone(db, () => cleanRuns(db, goneFinder()))
  db.close()
  for (const run of runs) console.log(`${run.lanes ? 'runs ' : 'waits'}  pid ${run.pid}  ${run.label}${run.alone ? ', alone' : ''}`)
  if (!runs.length) console.log('Nothing heavy runs.')
}

async function main() {
  const { values, positionals: [command] } = parseArgs({ allowPositionals: true, options: { for: { type: 'string' }, label: { type: 'string' }, alone: { type: 'boolean' } } })
  if (!command) return show()
  if (command !== 'take' || !Number(values.for) || !values.label) throw new Error('Usage: node tools/work-queue.mjs [take --for <pid> --label <what> [--alone]]')
  await takeHeavyTurn(values.label, { pid: Number(values.for), alone: values.alone })
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message)
    process.exit(1)
  })
}
