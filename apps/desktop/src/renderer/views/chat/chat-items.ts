import { appFormat } from '../../../shared/app-format.ts'
import { isChat, type Entry } from '../../../shared/models.ts'
import { askedFrom } from '../../../shared/old-host.ts'
import { foldsAway, linkOf } from './conversation-state.ts'
import { settledAs } from './requests.ts'
import { isWorkingStep } from './steps.ts'

export type ChatItem =
  | { id: string; kind: 'separator'; date: number }
  | { id: string; kind: 'entry'; entry: Entry; groupStart: boolean }
  /** One round of a conversation, or work handed out, as its capsule. */
  | { id: string; kind: 'conversation'; entry: Entry }
  /** Talks in a row that are over and brought nothing here, as one line; `entry` is the first. */
  | { id: string; kind: 'talks'; entry: Entry; entries: Entry[] }
  /** What led to an answer, as one line under it; `entry` is the answer. */
  | { id: string; kind: 'steps'; entry: Entry; entries: Entry[] }
  /** Approvals in a row that ended alike, as one line. */
  | { id: string; kind: 'requests'; entry: Entry; entries: Entry[] }
  /** One routine's runs in a row, as one counted line; `entry` is the latest (it has the routine's current name). */
  | { id: string; kind: 'routineRuns'; entry: Entry; entries: Entry[] }

/**
 * The routine whose run this line announces. The failure notices (`retry`; `error` style from hosts before 2.21) and
 * "Created routine" (no `runId`) name a routine too.
 */
const routineRun = (e: Entry) =>
  e.kind === 'notice' && e.data.runId && e.data.retry === undefined && e.data.style !== 'error' ? e.data.routineId : undefined

/**
 * A routine run's status line: its "Routine · <name>" or an automatic "Trying again" after a failure, which Show routine
 * runs off hides. A failure that waits on the user (`error` style), "Created routine" (no `runId`) and a workflow's
 * lines (a `runId`, no `routineId`) aren't.
 */
export const isRoutineStatus = (e: Entry) => e.kind === 'notice' && !!e.data.routineId && !!e.data.runId && e.data.style !== 'error'

/** The chat without routines' run lines unless `shown` (Settings → Chat → Show routine runs); a run's reply shows either way. */
export const showingRoutineRuns = (entries: Entry[], shown: boolean) => (shown ? entries : entries.filter((e) => !isRoutineStatus(e)))

const HOUR = 3_600_000

/**
 * Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's messages
 * arrive whole (Grok Bot's `send_message`); what it writes along the way is trace. Talks in a row that
 * brought nothing here fold into one line, so do approvals in a row that ended alike, and one routine's runs
 * in a row however far apart: the line stands where its latest run would, with that run's separator before it. A
 * separator's id is `sep-` and the id of the row after it (`rowIndex` finds that row once the separator is gone).
 * `steps`: what led to each answer is a line under it, where several bots answer.
 */
export function buildChat(entries: Entry[], { steps = false } = {}): ChatItem[] {
  const out: ChatItem[] = []
  // What each side did in each turn: several work at once, so what lies between two answers may be anyone's. A message that
  // asks somebody on the way is in no turn of its side's, and leaves that turn's steps for its answer.
  const led = new Map<string, Entry[]>()
  const turnOf = (e: Entry) => `${e.data.author}:${e.turn}`
  let lastDate: number | null = null
  let lastAuthor: string | null = null
  // What came before the routine line at the end of `out`, for its separator.
  let dateBeforeLine: number | null = null
  for (const e of entries) {
    if (steps && e.data.author && isWorkingStep(e)) {
      const its = led.get(turnOf(e))
      if (its) its.push(e)
      else led.set(turnOf(e), [e])
    }
    if (!isChat(e)) continue
    const id = e.kind === 'user' && e.data.clientNonce ? `user-${e.data.clientNonce}` : e.id
    const routine = routineRun(e)
    const previous = out.at(-1)
    if (routine && (previous?.kind === 'entry' || previous?.kind === 'routineRuns') && routineRun(previous.entry) === routine) {
      const runs = previous.kind === 'routineRuns' ? previous.entries : [previous.entry]
      out[out.length - 1] = { id: previous.id, kind: 'routineRuns', entry: e, entries: [...runs, e] }
      const before = out.at(-2)
      if (before?.kind === 'separator') out[out.length - 2] = { ...before, date: e.createdAt }
      else if (dateBeforeLine === null || e.createdAt - dateBeforeLine > HOUR) out.splice(-1, 0, { id: `sep-${previous.id}`, kind: 'separator', date: e.createdAt })
      lastDate = e.createdAt
      continue
    }
    if (routine) dateBeforeLine = lastDate
    const link = linkOf(e)
    if (link && previous?.kind === 'talks' && foldsAway(link)) {
      out[out.length - 1] = { ...previous, entries: [...previous.entries, e] }
      lastDate = e.createdAt
      continue
    }
    if (lastDate === null || e.createdAt - lastDate > HOUR) {
      out.push({ id: `sep-${id}`, kind: 'separator', date: e.createdAt })
      lastAuthor = null
    }
    if (link) {
      out.push(foldsAway(link) ? { id, kind: 'talks', entry: e, entries: [e] } : { id, kind: 'conversation', entry: e })
      lastAuthor = null
      lastDate = e.createdAt
      continue
    }
    const ending = settledAs(e)
    const last = out.at(-1)
    if (ending && last && last.kind !== 'separator' && settledAs(last.entry) === ending) {
      out[out.length - 1] = last.kind === 'requests' ? { ...last, entries: [...last.entries, e] } : { id: last.id, kind: 'requests', entry: last.entry, entries: [last.entry, e] }
      lastDate = e.createdAt
      continue
    }
    // In a group each bot is its own author, and each thread of its that asks.
    const author = e.kind === 'user' ? 'user' : e.kind === 'agent' ? speaker(e) : e.kind
    out.push({ id, kind: 'entry', entry: e, groupStart: author !== lastAuthor })
    lastAuthor = author === 'user' || e.kind === 'agent' ? author : null
    lastDate = e.createdAt
    // Those of a turn that ended without an answer are left out.
    const its = e.kind === 'agent' ? led.get(turnOf(e)) : undefined
    if (!its) continue
    led.delete(turnOf(e))
    out.push({ id: `steps-${id}`, kind: 'steps', entry: e, entries: its })
  }
  return out
}

/** Who says `e` and to whom, which the head of a run of messages says. */
const speaker = ({ data }: Entry) =>
  ['agent', data.author, data.fromThread?.taskId, data.fromChat, ...askedFrom(data.request).map(({ id }) => id)].join(':')

const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()

/** A call's length after its title or time: " · 00:16"; empty while it has none. */
export const callLength = (seconds?: number) =>
  seconds === undefined ? '' : ` · ${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`

export const relativeTime = {
  time: (ms: number) => appFormat.time(ms),
  /** Chat separator: Today 3:27 AM · Yesterday 5:20 PM · Sep 16 9:02 AM */
  separator(ms: number, tr: (text: string) => string = (text) => text) {
    const date = new Date(ms)
    const now = new Date()
    const yesterday = new Date(now.getTime() - 86_400_000)
    const day = sameDay(date, now) ? tr('Today') : sameDay(date, yesterday) ? tr('Yesterday') : appFormat.monthDay(ms)
    return `${day} ${appFormat.time(ms)}`
  },
  /** Roster stamp: 3:45 AM · Yesterday · Wednesday · Sep 16 */
  day(ms: number, tr: (text: string) => string = (text) => text) {
    const date = new Date(ms)
    const now = new Date()
    if (sameDay(date, now)) return appFormat.time(ms)
    if (sameDay(date, new Date(now.getTime() - 86_400_000))) return tr('Yesterday')
    if (now.getTime() - ms < 6 * 86_400_000) return appFormat.weekday(ms)
    return appFormat.monthDay(ms)
  },
}
