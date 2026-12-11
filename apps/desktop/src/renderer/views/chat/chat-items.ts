import { isChat, type Entry } from '../../../shared/models.ts'
import { entryIdsOf } from '../../lib/shown-window.ts'
import { settledAs } from './requests.ts'

export type ChatItem =
  | { id: string; kind: 'separator'; date: number }
  | { id: string; kind: 'entry'; entry: Entry; groupStart: boolean }
  /** Approvals in a row that ended alike, as one line. */
  | { id: string; kind: 'requests'; entry: Entry; entries: Entry[] }
  /** One routine's runs in a row, as one counted line; `entry` is the latest (it has the routine's current name). */
  | { id: string; kind: 'routineRuns'; entry: Entry; count: number }

/**
 * The routine whose run this line announces. The failure notices (`retry`; `error` style from hosts before 2.21) and
 * "Created routine" (no `runId`) name a routine too.
 */
const routineRun = (e: Entry) =>
  e.kind === 'notice' && e.data.runId && e.data.retry === undefined && e.data.style !== 'error' ? e.data.routineId : undefined

/**
 * The longest pause within one line of a routine's runs: over the separator's hour, so an hourly routine's runs,
 * which start a moment more or less than an hour apart, stay together.
 */
const ROUTINE_RUN_GAP = 65 * 60_000

/**
 * Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's messages
 * arrive whole (Grok Bot's `send_message`); what it writes along the way is trace. Approvals in a row
 * that ended alike fold into one item, and so do one routine's runs in a row (up to `ROUTINE_RUN_GAP` apart, with no separator between them).
 */
export function buildChat(entries: Entry[]): ChatItem[] {
  const out: ChatItem[] = []
  let lastDate: number | null = null
  let lastAuthor: string | null = null
  for (const e of entries.filter(isChat)) {
    const id = e.kind === 'user' && e.data.clientNonce ? `user-${e.data.clientNonce}` : e.id
    const routine = routineRun(e)
    const previous = out.at(-1)
    if (routine && (previous?.kind === 'entry' || previous?.kind === 'routineRuns') && routineRun(previous.entry) === routine && e.createdAt - previous.entry.createdAt <= ROUTINE_RUN_GAP) {
      out[out.length - 1] = { id: previous.id, kind: 'routineRuns', entry: e, count: previous.kind === 'routineRuns' ? previous.count + 1 : 2 }
      lastDate = e.createdAt
      continue
    }
    if (lastDate === null || e.createdAt - lastDate > 3_600_000) {
      out.push({ id: `sep-${id}`, kind: 'separator', date: e.createdAt })
      lastAuthor = null
    }
    const ending = settledAs(e)
    const last = out.at(-1)
    if (ending && last && last.kind !== 'separator' && settledAs(last.entry) === ending) {
      out[out.length - 1] = last.kind === 'requests' ? { ...last, entries: [...last.entries, e] } : { id: last.id, kind: 'requests', entry: last.entry, entries: [last.entry, e] }
      lastDate = e.createdAt
      continue
    }
    // In a group each bot is its own author.
    const author = e.kind === 'user' ? 'user' : e.kind === 'agent' ? `agent:${e.data.author ?? ''}` : e.kind
    out.push({ id, kind: 'entry', entry: e, groupStart: author !== lastAuthor })
    lastAuthor = author === 'user' || e.kind === 'agent' ? author : null
    lastDate = e.createdAt
  }
  return out
}

/**
 * A row's identity attributes. `data-entry-id` is what a quote's click looks for; `data-entry-ids` carries every host
 * entry the row shows, so a place or reveal filed under an entry that later merges into a group still finds that row.
 */
export function rowIdentity(item: ChatItem): Record<string, string | undefined> {
  const ids = entryIdsOf(item)
  return {
    'data-entry-id': item.kind === 'separator' ? undefined : item.entry.id,
    'data-entry-ids': ids.length > 0 ? ids.join(' ') : undefined,
  }
}

const time = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' })
const monthDay = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })
const weekday = new Intl.DateTimeFormat(undefined, { weekday: 'long' })

const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()

/** A call's length after its title or time: " · 00:16"; empty while it has none. */
export const callLength = (seconds?: number) =>
  seconds === undefined ? '' : ` · ${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`

export const relativeTime = {
  time: (ms: number) => time.format(new Date(ms)),
  /** Chat separator: Today 3:27 AM · Yesterday 5:20 PM · Sep 16 9:02 AM */
  separator(ms: number, tr: (text: string) => string = (text) => text) {
    const date = new Date(ms)
    const now = new Date()
    const yesterday = new Date(now.getTime() - 86_400_000)
    const day = sameDay(date, now) ? tr('Today') : sameDay(date, yesterday) ? tr('Yesterday') : monthDay.format(date)
    return `${day} ${time.format(date)}`
  },
  /** Roster stamp: 3:45 AM · Yesterday · Wednesday · Sep 16 */
  day(ms: number, tr: (text: string) => string = (text) => text) {
    const date = new Date(ms)
    const now = new Date()
    if (sameDay(date, now)) return time.format(date)
    if (sameDay(date, new Date(now.getTime() - 86_400_000))) return tr('Yesterday')
    if (now.getTime() - ms < 6 * 86_400_000) return weekday.format(date)
    return monthDay.format(date)
  },
  /** Grok-style compact age: now · 5m · 3h · 2d · Sep 3 */
  short(ms: number) {
    const s = Math.max(0, (Date.now() - ms) / 1000)
    if (s < 60) return 'now'
    if (s < 3600) return `${Math.floor(s / 60)}m`
    if (s < 86_400) return `${Math.floor(s / 3600)}h`
    if (s < 86_400 * 7) return `${Math.floor(s / 86_400)}d`
    return monthDay.format(new Date(ms))
  },
}
