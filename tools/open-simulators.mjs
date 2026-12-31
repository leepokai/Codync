// Which of the worktrees' own iPhone simulators (ios-simulator.mjs) are open, when each was last used, and the shutdown of
// one nobody uses: an open one holds 6 to 9 GB of memory, and is there again within seconds
// (docs/guides/dev-app/idle-simulators.md).
//
// One that a run has in the queue (a flow run, an Xcode test, the pictures) is in use for as long as that lasts. What is
// done by hand counts at the moment it begins: `start` and `serial`, a command Claude Code's hook sees
// (hooks/bash-guard.mjs), and any process that names the simulator, so that a forgotten `log stream` doesn't keep it open.
//
// Each open one has a process that looks after it (`watch`) and ends with it. One opened with `--window` stays open; so
// does every simulator that isn't a worktree's, and CI's, which goes with its runner.
import { execFileSync, spawn } from 'node:child_process'
import { closeSync, existsSync, openSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { cleanRuns, goneFinder, isGone, once, queueFile } from './queue-db.mjs'
import { isOurs } from './test-phone.mjs'
import { until } from './until.mjs'

/** What the name of a worktree's own simulator starts with, as `iosSimulator.prefix` says it: that file imports this one. */
export const PREFIX = 'Codync '
/** How many minutes a simulator stays open without use. CODYNC_SIMULATOR_IDLE_MINUTES sets another number, and 0 leaves it open. */
const IDLE_MINUTES = 10
/** How often the process that looks after one looks, in ms, and how many looks in a row may fail before it gives up. */
const LOOK_EVERY = 15_000, FAILED_LOOKS = 20
/** How long one `xcrun` may take: a boot takes minutes on a busy Mac, and just after one even `simctl list` took over one. */
const PATIENCE = 360_000

/** The number of minutes the environment says, else the one said `before`, else `IDLE_MINUTES`. */
export function idleMinutes(env = process.env, before = null) {
  const asked = env.CODYNC_SIMULATOR_IDLE_MINUTES
  return asked && Number(asked) >= 0 ? Number(asked) : before ?? IDLE_MINUTES
}

export function xcrun(args, env) {
  try {
    return execFileSync('xcrun', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: PATIENCE, env: { ...process.env, ...env } }).trim()
  } catch (e) {
    throw new Error(`xcrun ${args.join(' ')}: ${e.stderr?.trim() || e.message}`)
  }
}

/** This Mac's simulators, as simctl lists them ({ udid, name, state }). */
export const simulators = () => Object.values(JSON.parse(xcrun(['simctl', 'list', 'devices', '--json'])).devices).flat()

/** Those of these udids that are a worktree's own. */
export const oursAmong = (udids) => simulators().filter(({ udid, name }) => udids.includes(udid) && isOurs({ prefix: PREFIX }, name))

/** This computer's processes, a line each: pid, parent, when it started, its command line. */
const processes = () => execFileSync('ps', ['-axww', '-o', 'pid=,ppid=,lstart=,args='], { encoding: 'utf8', maxBuffer: 1 << 26, env: { ...process.env, LC_ALL: 'C' } })

/** Finds a simulator in a text, by its udid or its whole name: `Codync a` isn't in `Codync a-pictures`. */
const namedIn = ({ udid, name }) => new RegExp(`${udid}|${name.replaceAll('.', '\\.')}(?![A-Za-z0-9._-])`, 'i')

/**
 * What goes on for as long as it runs, by its process: an Xcode test (one of a checkout from before those took their place
 * in the queue by name), and a Maestro someone started without the runner. Not the driver a killed Maestro left behind
 * (no parent any more), which starts itself again for ever.
 */
const goesOn = (parent, args) => (/^(\S*\/)?xcodebuild /.test(args) && !(parent === '1' && args.includes('/maestro-driver-'))) || /^(\S*\/)?java .*maestro/.test(args)

/**
 * What the processes `ps` lists tell of a simulator: whether it is `open`, whether something is `busy` with it, and when
 * the last one that names it began (`used`, in ms).
 */
export function seenIn(ps, simulator) {
  const its = namedIn(simulator)
  // An app that runs in it is no one's use of it.
  const inside = new RegExp(`^\\S*/${simulator.udid}/data/`)
  const seen = { open: false, busy: false, used: 0 }
  for (const line of ps.split('\n')) {
    const [, parent, started, args] = (its.test(line) && line.match(/^\s*\d+\s+(\d+)\s+(\w+ \w+ +\d+ [\d:]+ \d+)\s+(.*)$/)) || []
    if (!args) continue
    if (args.startsWith('launchd_sim ')) seen.open = true
    else if (!inside.test(args)) {
      seen.busy ||= goesOn(parent, args)
      seen.used = Math.max(seen.used, Date.parse(started))
    }
  }
  return seen
}

const rowOf = (db, udid) => db.prepare('SELECT * FROM simulators WHERE udid = ?').get(udid)
const takeOut = (db, udid) => db.prepare('DELETE FROM simulators WHERE udid = ?').run(udid)
const noteUse = (db, udid, used = Date.now()) => db.prepare('UPDATE simulators SET used = ? WHERE udid = ?').run(used, udid)
const lives = (pid, started) => Boolean(pid) && !isGone({ pid, started })
const isWatched = (row) => lives(row.watcher, row.watcher_started)
const beingClosed = (row) => lives(row.closer, row.closer_started)
/** Whether it stays open however long nobody uses it, so that nothing looks after it. */
const staysOpen = ({ shown, idle }) => Boolean(shown) || !idle

/**
 * Takes out the others of this name that were shut down. simctl tells no one when a simulator is deleted, so this one may
 * have come in the place of one, and who asks by name means the one that is open.
 */
function takeOutOthers(db, { udid, name }) {
  const others = db.prepare('SELECT * FROM simulators WHERE name = ? AND udid <> ? AND closed IS NOT NULL').all(name, udid)
  for (const other of others) if (!beingClosed(other)) takeOut(db, other.udid)
}

/** Why a simulator was shut down, and how it comes back, in words. `script`: where ios-simulator.mjs is, for who reads this. */
const shutDown = ({ name, closed, why }, script = 'tools/ios-simulator.mjs') => ({
  why: `${name} was shut down at ${new Date(closed).toTimeString().slice(0, 5)}, ${why}.`,
  how: `\`node ${script} start ${name.slice(PREFIX.length)}\` opens it again: its apps, sign-in and pairing are still there, and nothing runs in it until you launch it.`,
})

/**
 * Waits for a shutdown of the simulator that has begun, and notes a use of one that is open, so that none begins now.
 * Resolves to why it isn't open and how it comes back (`shutDown`) when it was shut down for want of use, else null.
 */
export async function settle(udid) {
  if (process.env.CI) return null
  const row = await until(() => once((db) => {
    const found = rowOf(db, udid) ?? {}
    if (beingClosed(found)) return null
    if (!found.closed) noteUse(db, udid)
    return found
  }), { timeout: PATIENCE, what: `The end of the shutdown of simulator ${udid}` })
  return row.closed ? shutDown(row) : null
}

/**
 * Notes that the simulator is open and used now, and has it looked after. `shown`: whether it is in a window. Left out for one
 * that was open already: that stays as it was, and so does its idle time unless the environment says another.
 */
export function inUse({ udid, name, shown }) {
  if (process.env.CI) return
  const lookedAfter = once((db) => {
    const row = rowOf(db, udid)
    const before = shown === undefined && !row?.closed ? row : undefined
    const now = { shown: Number(shown ?? before?.shown ?? 0), idle: idleMinutes(process.env, before?.idle) }
    // What looks after one that stays open from now on ends at its next look.
    const watcher = row && !staysOpen(now) && isWatched(row) ? row.watcher : null
    db.prepare(`INSERT INTO simulators (udid, name, used, shown, idle) VALUES (?, ?, ?, ?, ?)
      ON CONFLICT DO UPDATE SET used = excluded.used, shown = excluded.shown, idle = excluded.idle, watcher = ?, closed = NULL, why = NULL`)
      .run(udid, name, Date.now(), now.shown, now.idle, watcher)
    takeOutOthers(db, { udid, name })
    return staysOpen(now) || watcher
  })
  if (!lookedAfter) lookAfter(udid, name)
}

/** Takes out a simulator that somebody stopped or deleted; what looked after it ends. */
export function forget(udid) {
  if (process.env.CI) return
  once((db) => takeOut(db, udid))
}

/**
 * An Xcode test on these simulators has its place in the queue, so none of them is shut down before it ends. Waits for a
 * shutdown that had begun, and has the worktrees' own ones looked after: Xcode opens one that isn't open.
 */
export async function tested(udids) {
  if (process.env.CI) return
  for (const { udid, name, state } of oursAmong(udids)) {
    await settle(udid)
    inUse({ udid, name, shown: state === 'Shutdown' ? false : undefined })
  }
}

/**
 * A command line, for Claude Code's hook: `text` asks something of the simulators it names, or of `own` when it names none.
 * Notes that they are used; returns why one isn't open and how it comes back (`shutDown`, with `script`), else null.
 */
export function usedByHand(text, own, script) {
  if (process.env.CI || !existsSync(queueFile())) return null
  const rows = once((db) => db.prepare('SELECT * FROM simulators').all())
  const named = rows.filter((row) => namedIn(row).test(text))
  let shut = null
  for (const row of named.length ? named : rows.filter(({ name }) => name === own)) {
    if (row.closed && (beingClosed(row) || !seenIn(processes(), row).open)) shut ??= shutDown(row, script)
    else inUse({ udid: row.udid, name: row.name })
  }
  return shut
}

/**
 * Starts the process that looks after a simulator. It has to outlast who asks for it: the command, the task and the
 * worktree may all end first, and the clean-up after each stops the processes under it or in its folder. So a shell that
 * ends at once starts it, in no folder of anyone's, and with none of this process's variables but the few it needs. What
 * goes wrong with it is in `simulators.log`, beside the queue.
 */
function lookAfter(udid, name) {
  const { HOME, PATH, TMPDIR, DEVELOPER_DIR } = process.env
  const env = { HOME, PATH, TMPDIR, DEVELOPER_DIR, LOOKS_AFTER: import.meta.url }
  // The name is for whoever reads the process list.
  const code = `import(process.env.LOOKS_AFTER).then((it) => it.watch('${udid}')) // ${name}`
  const log = openSync(join(dirname(queueFile()), 'simulators.log'), 'a')
  spawn('/bin/sh', ['-c', '"$@" &', 'sh', process.execPath, '-e', code], { cwd: '/', detached: true, stdio: ['ignore', 'ignore', log], env }).unref()
  closeSync(log)
}

/** Makes this process the one that looks after a simulator; false when another does, or it stays open. */
const claim = (udid) => once((db) => {
  const row = rowOf(db, udid)
  if (!row || staysOpen(row) || isWatched(row)) return false
  db.prepare('UPDATE simulators SET watcher = ?, watcher_started = ? WHERE udid = ?').run(process.pid, performance.timeOrigin, udid)
  return true
})

/** Looks after a simulator for as long as it is open: shuts it down once nobody has used it for its idle time. */
export async function watch(udid) {
  if (!claim(udid)) return
  const gone = goneFinder()
  for (let failed = 0, next = LOOK_EVERY; ;) {
    try {
      next = look(udid, gone)
      if (!next) return
      failed = 0
    } catch (error) {
      // The file was busy for long or no process could be started: that says nothing about the simulator, so it looks again.
      if (++failed === FAILED_LOOKS) throw error
    }
    // sleep-ok: how often it looks; nothing tells one process that another used a simulator.
    await pause(next)
  }
}

/** One look at it. In how many ms the next is due, or 0: there is nothing to look after once it isn't open any more, is to stay open, or this shut it down. */
function look(udid, gone) {
  // The queue went with the home folder it was in, a test's.
  if (!existsSync(queueFile())) return 0
  const held = (db, { name }) => cleanRuns(db, gone).some((run) => run.lanes && run.phones.some((phone) => phone === udid || phone === name))
  const row = once((db) => {
    const found = rowOf(db, udid)
    const run = found && held(db, found)
    if (run) noteUse(db, udid)
    return found && { ...found, run }
  })
  // Opened again meanwhile, it has another process that looks after it; one that is to stay open has none.
  if (row?.watcher !== process.pid) return 0
  const idle = row.idle * 60_000, soon = Math.min(LOOK_EVERY, idle / 10)
  if (row.run) return soon
  const seen = seenIn(processes(), row)
  const used = seen.busy ? Date.now() : Math.max(row.used, seen.used)
  const next = once((db) => {
    // Whoever used it since the look began did so without this look seeing it: look again.
    if (rowOf(db, udid)?.used !== row.used || held(db, row)) return 'again'
    if (!seen.open) {
      takeOut(db, udid)
      return 'end'
    }
    noteUse(db, udid, used)
    if (Date.now() - used < idle) return 'again'
    // From here on, who wants it waits until it is closed (`settle`).
    db.prepare('UPDATE simulators SET closer = ?, closer_started = ?, closed = ?, why = ? WHERE udid = ?')
      .run(process.pid, performance.timeOrigin, Date.now(), `after ${row.idle} minutes without use`, udid)
    return 'close'
  })
  return next === 'end' || (next === 'close' && close({ ...row, used })) ? 0 : soon
}

/** Shuts down a simulator marked as being closed; false when someone has begun to use it since, or it wouldn't shut down. */
function close({ udid, name, used }) {
  let closed = false
  try {
    const seen = seenIn(processes(), { udid, name })
    if (!seen.busy && seen.used <= used && once((db) => rowOf(db, udid).used) === used) {
      xcrun(['simctl', 'shutdown', udid])
      closed = true
    }
  } finally {
    once((db) => db.prepare(`UPDATE simulators SET closer = NULL, ${closed ? 'watcher = NULL' : 'closed = NULL, why = NULL'} WHERE udid = ?`).run(udid))
  }
  return closed
}
