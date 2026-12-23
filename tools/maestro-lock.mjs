// One run at a time drives phones on a Mac: a Maestro batch (maestro-run.mjs) and the iPhone's pictures
// (ui-screenshots/ios.mjs) hold this lock meanwhile (docs/guides/test-stack.md#phones-maestro).
import { existsSync, mkdirSync, readFileSync, lstatSync, rmdirSync, rmSync, writeFileSync } from 'node:fs'
import { userInfo } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { until } from './until.mjs'

/** The Mac's, or a test's own. */
const LOCK = join(process.env.MAESTRO_LOCK_ROOT ?? `${process.platform === 'darwin' ? '/private/tmp' : '/tmp'}/claude-${userInfo().uid}`, 'maestro.lock')
/** How long one waits for its turn: longer than any batch takes. */
const TURN = 3_600_000

/** What a file of the lock says, nothing when it isn't there (any more). */
function read(file) {
  try {
    return readFileSync(join(LOCK, file), 'utf8').trim()
  } catch (error) {
    if (error.code === 'ENOENT') return ''
    throw error
  }
}

/** Whether process `pid` still runs. */
function running(pid) {
  try {
    process.kill(pid, 0)
    return true
  } catch (error) {
    return error.code === 'EPERM'
  }
}

/**
 * The lock there is, or null. It is stale once its worktree is gone, or the runner its `pid` names (a run killed by
 * `timeout` never reaches its `finally`), or, with no `pid`, after an hour.
 */
function found() {
  const entry = lstatSync(LOCK, { throwIfNoEntry: false })
  if (entry && !entry.isDirectory()) throw new Error(`Expected a directory at ${LOCK}`)
  const made = entry?.mtimeMs
  if (made === undefined) return null
  const [owner, pid] = [read('owner'), Number(read('pid'))]
  const alive = pid > 0 ? running(pid) : Date.now() - made <= 3_600_000
  return { owner, stale: !alive || (owner !== '' && !existsSync(owner)) }
}

/** Only the files a driver writes. Leave unexpected contents alone. */
function removeLock() {
  for (const name of ['owner', 'pid']) rmSync(join(LOCK, name), { force: true })
  rmdirSync(LOCK)
}

/**
 * Takes the lock, a stale one over. Returns its release, which removes it only while it is still this run's. Throws
 * an error of code EEXIST while another run has it.
 */
export function lock() {
  const other = found()
  if (other && !other.stale) throw Object.assign(new Error(`Another run drives this computer's phones (${other.owner || 'no owner'}, ${LOCK}): wait for it.`), { code: 'EEXIST' })
  if (other) removeLock()
  mkdirSync(dirname(LOCK), { recursive: true })
  mkdirSync(LOCK)
  writeFileSync(join(LOCK, 'owner'), resolve(import.meta.dirname, '..'))
  writeFileSync(join(LOCK, 'pid'), String(process.pid))
  return () => {
    if (read('pid') === String(process.pid)) removeLock()
  }
}

/** Takes the lock once it is free, and says once what it waits for. `signal` ends the wait. */
export async function lockInTurn(signal) {
  let said = false
  return until(() => {
    signal.throwIfAborted()
    try {
      return lock()
    } catch (error) {
      if (error.code !== 'EEXIST') throw error
      if (!said) console.error(error.message)
      said = true
    }
  }, { timeout: TURN, every: 1000, what: 'A turn at the phones' })
}
