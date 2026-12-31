// Who may open an iPhone simulator (docs/guides/dev-app/idle-simulators.md#how-many-are-open-at-once). An open one holds 6 to
// 9 GB of memory, so only so many are open at once. The queue (work-queue.mjs) asks here for each run in the order they came:
// one nobody uses is shut down for it, or it waits.
import { PREFIX } from './open-simulators.mjs'

const UDID = /^[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}$/i
/** Whether a run's phone is an iPhone simulator: its udid, or the name of a worktree's own that isn't made yet. */
export const isSimulator = (phone) => UDID.test(phone) || phone.startsWith(PREFIX)

const has = (phones, { udid, name }) => phones.includes(udid) || phones.includes(name)

/** The simulators of `run` that aren't in `open`, as it will have them open: they count from now on, and are never shut down for another. */
const opens = (run, open) => run.phones.filter((phone) => isSimulator(phone) && !open.some((one) => has([phone], one)))
  .map((phone) => ({ udid: phone, name: phone, spare: Infinity }))

/** Whether `run` waits for a place of its own: with its simulators open it needs none. */
export const needsPlace = (run, open) => opens(run, open).length > 0

/** The open simulators, with those the runs that have their turn are about to open. */
export const withComing = (open, running) => running.reduce((all, run) => [...all, ...opens(run, all)], open)

/**
 * Makes room for `run` to open its simulators: `closes` are the ones to shut down for it, none when there is room. When it
 * has to wait there is `awaits` instead, the ones it gets as soon as nobody uses them: no later run may use them first, or
 * it might wait for ever. Those in `taken` are in use, or somebody before it wants them.
 *
 * `open` has { udid, name, used, spare, stays }: `spare` is when one may be shut down for another (Infinity: who uses it
 * isn't known), `stays` that it never is, as it is somebody's own or in a window.
 */
export function makeRoom(run, open, taken, { limit, now = Date.now() }) {
  const others = open.filter((one) => !has(run.phones, one))
  const closing = others.filter(({ stays }) => !stays)
  // Those that stay count too, but leave the worktrees a place.
  const most = Math.max(1, limit - (others.length - closing.length))
  const wanted = run.phones.filter(isSimulator).length
  // One that needs more than there are has them all to itself; and where too many are open already, it is one for one.
  const lacking = Math.min(closing.length + wanted - most, closing.length, opens(run, open).length)
  if (lacking <= 0) return { closes: [] }
  const free = closing.filter((one) => one.spare < Infinity && !has([...taken], one))
  const unused = free.filter(({ spare }) => spare <= now).sort((a, b) => a.used - b.used)
  if (unused.length >= lacking) return { closes: unused.slice(0, lacking) }
  return { awaits: free.sort((a, b) => a.spare - b.spare).slice(0, lacking) }
}

const time = (ms) => new Date(ms).toTimeString().slice(0, 5)

/** What is open while `run` waits for a place, in words: which simulators, and why each stays open for now. */
export function inTheWay(run, open, running, limit) {
  const why = (one) => {
    const on = running.find(({ phones }) => has(phones, one))
    if (on) return `${on.label} runs`
    if (one.stays) return one.name.startsWith(PREFIX) ? 'in a window' : "someone's own"
    return one.spare < Infinity ? `used at ${time(one.used)}, can be shut down from ${time(one.spare)}` : 'opened by an older checkout or past its scripts, so nobody knows when it was used'
  }
  const list = open.filter((one) => !has(run.phones, one)).map((one) => `${one.name} (${why(one)})`).join(', ')
  return `a place for its simulator, since ${limit} can be open at once here: ${list}`
}
