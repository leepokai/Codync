#!/usr/bin/env node
// Whose turn it is on this computer (docs/guides/working-together.md#heavy-work-takes-turns). Heavy work (a host or app
// build, the host's tests, a phone's boot, a flow run) takes a place in the queue and starts once fewer than `HEAVY_JOBS`
// others run. A flow run also waits until nobody is on its phones or its sandbox's host and there is room for its phones
// (docs/guides/test-stack/maestro.md#several-runs-at-once), and what opens an iPhone simulator until one more may be open
// (simulator-places.mjs). Work starts in the order it came, except past one that waits for its phones. A quiet run (`alone`,
// a measurement) has the computer to itself: it waits for all that runs, and nothing starts before it is done. What a job
// with a place starts itself runs in that place, which the job gives back while that has to wait. In CI only the phones count.
//
//   node tools/work-queue.mjs                                         what runs and what waits
//   node tools/work-queue.mjs take --for <pid> --label <what> [--alone] [--phones <udid>,…]
//                                    returns once that process may start; its place is free again when it ends
//
// The queue is a SQLite file (queue-db.mjs). A run takes its entry out when it ends; a killed one's goes when the next run
// looks, since its process is gone.
import { spawnSync } from 'node:child_process'
import { realpathSync, rmSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { close, markClosing, openNow, phoneLimit, simulators as devices, tested } from './open-simulators.mjs'
import { alone, cleanRuns, drop, goneFinder, hold, nest, open } from './queue-db.mjs'
import { inTheWay, isSimulator, makeRoom, needsPlace, withComing } from './simulator-places.mjs'

/** How often a waiting run looks again, in ms, and one that opens simulators: that asks simctl each time. */
const LOOK_EVERY = 1_000, LOOK_AT_SIMULATORS_EVERY = 3_000
/** How much heavy work one computer does at once. */
const HEAVY_JOBS = 2
/** How often simctl may fail a waiting run: it does now and then while others boot theirs, which mustn't cost the run its place in the queue. */
const SIMCTL_TRIES = 5

/** What a run that waits for a simulator's place is told, once: that can take long, and an agent's command is cut off after a few minutes. */
const LONG_WAIT = "This can take minutes. A command that is cut off while it waits goes to the end of the queue when it is started again, so run it through `python3 tools/run-long.py --limit <seconds> -- '<command>'`, whose limit doesn't count the wait."

/** `HEAVY_JOBS`, or what CODYNC_HEAVY_JOBS says; a CI runner does one job's work and has no one to share with. */
export const heavyLimit = (env = process.env) => Number(env.CODYNC_HEAVY_JOBS) || (env.CI ? Infinity : HEAVY_JOBS)

/** Whether `run` was started by one that has a place, and so runs in it. */
const isInside = (runs, run) => runs.some((other) => other.id === run.parent)

/**
 * The waiting runs in the order they are asked: as they came, and what a job started when that job came, which it runs in or
 * which is in its place meanwhile (`idleJob`). What a job that has a phone or the computer to itself started goes first,
 * as anyone may be waiting for that job.
 */
function inTurn(runs) {
  const came = (run) => {
    const job = runs.find((other) => other.id === run.parent || other.parent === run.id)
    if (!job) return run.id
    return job.alone || job.phones.length ? 0 : job.id
  }
  return runs.filter((run) => !run.lanes).sort((a, b) => came(a) - came(b) || a.id - b.id)
}

/** `makeRoom`, or for whoever asks without the open simulators what `run` found at its own last look. */
const placeFor = (run, open, taken, limit) => open ? makeRoom(run, open, taken, limit) : { closes: run.place ? undefined : [] }

/**
 * The waiting runs that may start now, of `runs` in the order they came: {id, sandbox, phones, alone, parent, place, lanes},
 * with `lanes` null while a run waits. `limit` is the most phones and `jobs` the most heavy work at once. `simulators` are the
 * open ones (`openNow`), or null when whoever asks opens none: it goes by the `place` a run found it waits for at its own last
 * look. Returns `next`, by id the simulators each has shut down first, and `held`, by id whether a run that waits for phones
 * waits for a simulator's place, its own or that of one before it. These hold up no other work.
 */
export function nextRuns(runs, { limit, jobs, simulators = null }) {
  const uses = (run) => [...(run.sandbox ? [`sandbox ${run.sandbox}`] : []), ...run.phones]
  const inside = (run) => isInside(runs, run)
  const running = runs.filter((run) => run.lanes)
  const taken = new Set(running.flatMap(uses)), awaited = new Set()
  let room = limit - running.flatMap((run) => run.phones).length
  let busy = running.filter((run) => !inside(run)).length
  let quiet = running.some((run) => run.alone)
  let open = simulators && withComing(simulators, running)
  let stopped = false
  const next = new Map(), held = new Map()
  for (const run of inTurn(runs)) {
    const own = !inside(run)
    // Nobody overtakes one that waits for a place or for quiet, or it might never come: what it needs is kept for it, and
    // only what runs in a job's place still starts.
    if (own && (quiet || busy >= jobs || (run.alone && busy > 0))) stopped = true
    const waits = own && stopped
    const blocked = uses(run).some((use) => taken.has(use))
    const behind = uses(run).some((use) => awaited.has(use))
    // Whoever comes later for the same phone or host waits for this run too.
    for (const use of uses(run)) taken.add(use)
    // Nor does another on phones overtake one that waits for room, or one on two phones might never find both; one on
    // more phones than the limit has them all to itself.
    const full = run.phones.length > Math.max(room, 0) && room < limit
    if (full && !blocked) room = 0
    const { closes, awaits = [] } = blocked || behind ? {} : placeFor(run, open, [...taken, ...awaited], limit)
    for (const { udid, name } of awaits) awaited.add(udid).add(name)
    if (!closes || full) {
      if (!waits) held.set(run.id, behind || (!blocked && !closes))
      continue
    }
    if (open) open = withComing(open.filter((one) => !closes.includes(one)), [run])
    room -= run.phones.length
    if (waits) continue
    if (own) busy += 1
    if (run.alone) quiet = true
    next.set(run.id, closes)
  }
  return { next, held }
}

const labels = (runs) => runs.map((run) => run.label).join(', ')

/**
 * What run `id` waits for, in words. `place` is what `nextRuns` says of it in `held`: true when it waits for a simulator's
 * place, for which the open `simulators` are needed too.
 */
export function waitsFor(runs, id, { limit, jobs, simulators, place }) {
  const started = runs.filter((run) => run.lanes), queue = inTurn(runs)
  const at = queue.findIndex((run) => run.id === id), mine = queue[at], before = queue.slice(0, at)
  const same = [...started, ...before].find((run) => (mine.sandbox && run.sandbox === mine.sandbox) || run.phones.some((phone) => mine.phones.includes(phone)))
  if (same) return `another run of ${same.label} to end`
  if (place) {
    const open = withComing(simulators, started)
    if (needsPlace(mine, open)) return inTheWay(mine, open, started, limit)
    // Its own is open, and is shut down for one before it, now or as soon as nobody uses it.
    return `${before.find((run) => needsPlace(run, open)).label}, which goes first and needs the place of its simulator`
  }
  const [running, ahead] = [started, before].map((list) => list.filter((run) => !isInside(runs, run)))
  const quiet = running.find((run) => run.alone)
  const why = quiet ? 'which has this computer to itself'
    : mine.alone ? 'since it needs this computer to itself'
      : running.length < jobs && mine.phones.length ? `since ${limit} phone${limit === 1 ? '' : 's'} can run flows at once here`
        : `since ${jobs} heavy job${jobs === 1 ? '' : 's'} can run at once here`
  const turn = `its turn, ${ahead.length} ahead of it${ahead.length ? ` (${labels(ahead)})` : ''}`
  return running.length ? `${turn}: ${labels(running)} still run${running.length === 1 ? 's' : ''}, ${why}` : turn
}

/**
 * The job that started `run`, if it has nothing to do while that waits: it gives its place back then, for others to work in.
 * The run takes a place of its own with its phones, as any other does, and the job is in that one until the run ends (`nest`).
 */
export function idleJob(runs, run) {
  const job = runs.find((other) => other.id === run.parent)
  // A quiet job keeps everyone else away, and one that has another test running works on.
  return job && !job.alone && !runs.some((other) => other.lanes && other.parent === job.id) ? job : null
}

/** The lowest `count` numbers no run in `runs` holds: what sets apart the ports of runs side by side. */
function freeLanes(runs, count) {
  const held = new Set(runs.flatMap((run) => run.lanes ?? []))
  const lanes = []
  for (let lane = 0; lanes.length < count; lane += 1) if (!held.has(lane)) lanes.push(lane)
  return lanes
}

/** This Mac's simulators. */
async function listed(tries = SIMCTL_TRIES) {
  try {
    return devices()
  } catch (error) {
    if (tries === 1) throw error
    // sleep-ok: nothing tells when CoreSimulator answers again.
    await pause(LOOK_EVERY)
    return listed(tries - 1)
  }
}

/** `pid` and the processes it descends from. */
function lineage(pid) {
  const parents = new Map(spawnSync('ps', ['-Ao', 'pid=,ppid='], { encoding: 'utf8', maxBuffer: 1 << 26 }).stdout?.trim().split('\n').map((line) => line.trim().split(/\s+/).map(Number)))
  const line = [pid]
  while (parents.get(line.at(-1)) > 1) line.push(parents.get(line.at(-1)))
  return line
}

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
export async function takeTurn({ sandbox = '', phones = [], label, alone: quiet = false, pid = process.pid }, { limit = phoneLimit(), jobs = heavyLimit(), file, signal, say = console.log } = {}) {
  const db = open(file)
  const gone = goneFinder()
  // Another process is already running: from now on its pid is its own.
  const started = pid === process.pid ? performance.timeOrigin : Date.now()
  const line = lineage(pid)
  const id = alone(db, () => {
    const around = cleanRuns(db, gone).filter((run) => run.lanes && line.includes(run.pid))
    const [parent] = around
    if (parent && phones.every((phone) => around.some((run) => run.phones.includes(phone)))) return null
    return Number(db.prepare('INSERT INTO runs (pid, started, sandbox, phones, label, alone, parent) VALUES (?, ?, ?, ?, ?, ?, ?)')
      .run(pid, started, sandbox, JSON.stringify(phones), label, Number(quiet), parent?.id ?? null).lastInsertRowid)
  })
  if (id === null) {
    db.close()
    return { lanes: [], leave: () => {} }
  }
  const leave = () => {
    drop(db, id)
    db.close()
  }
  const opens = !process.env.CI && phones.some(isSimulator)
  const setLanes = (lanes) => db.prepare('UPDATE runs SET lanes = ? WHERE id = ?').run(lanes && JSON.stringify(lanes), id)
  /** Its place, its phones and its simulators' places in one step: none is held while it waits for another. */
  const look = async () => {
    const at = Date.now()
    // Before it has the queue to itself: simctl takes its time on a busy Mac.
    const list = opens ? await listed() : null
    return alone(db, () => {
      const runs = cleanRuns(db, gone)
      const mine = runs.find((run) => run.id === id)
      if (!mine) throw new Error(`${label} ended while it waited for its turn.`)
      const limits = { limit, jobs, simulators: list && openNow(db, list, at) }
      const { next, held } = nextRuns(runs, limits)
      const closes = next.get(id), place = held.get(id)
      hold(db, id, place)
      if (!closes) {
        const job = idleJob(runs, mine)
        if (job) nest(db, job, mine)
        // One that isn't open yet goes by its udid in the queue.
        const waiting = (list ?? []).reduce((text, { udid, name }) => text.replaceAll(udid, name), waitsFor(runs, id, { ...limits, place }))
        return { long: place, waiting }
      }
      const lanes = freeLanes(runs, phones.length)
      setLanes(lanes)
      for (const { udid } of closes) markClosing(db, udid, `to make room for ${label}`)
      return { lanes, closes }
    })
  }
  let broke = 0
  /** Shuts one down for this run; false when it stays open, since somebody has begun to use it or simctl failed. */
  const shut = (one) => {
    try {
      return close(one)
    } catch (error) {
      if (++broke === SIMCTL_TRIES) throw error
      return false
    }
  }
  try {
    for (let told, warned = Boolean(process.env.CODYNC_RUN); ;) {
      signal?.throwIfAborted()
      const { lanes, closes, waiting, long } = await look()
      // Where one stays open this waits on. It tries each: that takes its mark back.
      if (lanes && closes.map(shut).every(Boolean)) return { lanes, leave }
      if (lanes) setLanes(null)
      else if (waiting !== told) {
        say(`Waiting for ${(told = waiting)}.`)
        if (long && !warned) say(LONG_WAIT)
        warned ||= long
        tellRun(waiting)
      }
      // sleep-ok: how often a waiting run looks again; another process's end gives no event here.
      await pause(opens ? LOOK_AT_SIMULATORS_EVERY : LOOK_EVERY, undefined, { signal }).catch(() => signal.throwIfAborted())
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

/** A turn for heavy work that isn't a flow run: `what` it is, and the `phones` a test is on. What it waits for goes to stderr; `signal` ends the wait. */
export async function takeHeavyTurn(what, { pid, alone: quiet, phones, signal } = {}) {
  if (heavyLimit() === Infinity) return { leave: () => {} }
  return takeTurn({ label: `${what} (${checkout()})`, pid, alone: quiet, phones }, { signal, say: console.error })
}

function show() {
  const db = open()
  const runs = alone(db, () => cleanRuns(db, goneFinder()))
  db.close()
  for (const run of runs) console.log(`${run.lanes ? 'runs ' : 'waits'}  pid ${run.pid}  ${run.label}${run.alone ? ', alone' : ''}`)
  if (!runs.length) console.log('Nothing heavy runs.')
}

async function main() {
  const { values, positionals: [command] } = parseArgs({ allowPositionals: true, options: { for: { type: 'string' }, label: { type: 'string' }, alone: { type: 'boolean' }, phones: { type: 'string', default: '' } } })
  if (!command) return show()
  if (command !== 'take' || !Number(values.for) || !values.label) throw new Error('Usage: node tools/work-queue.mjs [take --for <pid> --label <what> [--alone] [--phones <udid>,…]]')
  const phones = values.phones.split(',').filter(Boolean)
  await takeHeavyTurn(values.label, { pid: Number(values.for), alone: values.alone, phones })
  if (phones.length) await tested(phones)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message)
    process.exit(1)
  })
}
