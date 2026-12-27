import { appFormat } from '../../../shared/app-format.ts'
import { trNow } from '../../lib/tr-now.ts'

// Routines (kit Routine.swift, RoutineScheduleDraft.swift). The host hydrates, compiles,
// validates and describes schedules; the app only keeps form values.

export interface RoutineTrigger {
  type: string
  seconds?: number | null
  at?: number | null
  expression?: string | null
  timeZone?: string | null
  source?: string | null
  event?: string | null
  filters?: Record<string, string> | null
}

export interface Routine {
  id: string
  botId: string
  name: string
  instruction: string
  triggers: RoutineTrigger[]
  enabled: boolean
  createdAt: number
  updatedAt: number
  triggerDescriptions: string[]
  nextRunAt?: number | null
  timeoutSeconds?: number | null
  lastError?: string | null
  /** The folder its runs work in (each in a thread of its own); null or absent: the bot's own. */
  folder?: string | null
  /** Its agent needs the user (a sign-in, an install): its scheduled runs wait until that agent works. */
  needsSetup?: RoutineSetupNeed | null
}

/** What a routine waits for: `agent`'s id, its `name`, and what the user has to do. */
export interface RoutineSetupNeed {
  agent: string
  name: string
  setup: 'sign_in' | 'install'
  since: number
}

/** A routine waiting for its agent: the line saying so, through `tr`; null when it isn't waiting. */
export const waitingLine = (routine: Routine, tr: (text: string) => string) => {
  const need = routine.needsSetup
  if (!need) return null
  const text = need.setup === 'install' ? 'Waiting for {agent} to be installed' : 'Waiting for {agent} sign-in'
  return tr(text).replaceAll('{agent}', () => need.name)
}

export interface RoutineRun {
  id: string
  routineId: string
  botId: string
  status: string
  createdAt: number
  finishedAt?: number | null
  detail?: string | null
  /** A retry of a run that failed before acting waits until then. */
  notBefore?: number | null
}

export const isActiveRun = (run: RoutineRun) => ['pending', 'starting', 'running', 'recovering'].includes(run.status)

/** `saveRoutine`'s `folder`, on a host that has it: the path, or null for the bot's own folder. */
export const folderField = (folder: string | null, supported: boolean) => (supported ? { folder: folder || null } : {})

/** A run's status in the routines list; a waiting retry says when it goes. */
export function runLabel(run: RoutineRun, now = Date.now()) {
  switch (run.status) {
    case 'pending':
      if (run.notBefore && run.notBefore > now) {
        const at = appFormat.time(run.notBefore)
        return trNow('Retrying at {time}').replaceAll('{time}', () => at)
      }
      return run.notBefore ? trNow('Retrying') : trNow('Queued')
    case 'starting':
      return trNow('Starting')
    case 'running':
      return trNow('Running')
    case 'recovering':
      return trNow('Resuming after restart')
    case 'failed':
      return trNow('Failed')
    case 'interrupted':
      return trNow('Interrupted')
    default:
      return trNow(run.status.charAt(0).toUpperCase() + run.status.slice(1))
  }
}

/** A deadline a bot set for itself: one later turn in its own chat, then it is gone. */
export interface FollowUp {
  id: string
  botId: string
  /** When it is due (Unix ms). */
  at: number
  note: string
  createdAt: number
}

/** When a waiting follow-up happens, for its row: the time today, the date too on another day, as `locale` writes them. */
export function followUpLine(followUp: FollowUp, locale: string, now = Date.now()) {
  // Due and waiting its turn behind what the bot is doing.
  if (followUp.at <= now) return trNow('Follow-up due now')
  const at = new Date(followUp.at)
  const today = at.toDateString() === new Date(now).toDateString()
  const when = today ? at.toLocaleTimeString(locale, { timeStyle: 'short' }) : at.toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' })
  return trNow('Follow-up at {time}').replaceAll('{time}', () => when)
}

export interface RoutineListing {
  routines: Routine[]
  runs: RoutineRun[]
  /** The follow-ups still waiting; a host from before them sends none. */
  followUps?: FollowUp[]
}

/** `url` is public through the Codync cloud (null while the cloud is off), `localUrl` works on the host itself. */
export interface RoutineWebhook {
  url?: string | null
  localUrl: string
  key: string
  connected: boolean
  /** In no account, so public deliveries can't reach it. */
  needsAccount?: boolean
}

/** Form values only. */
export interface RoutineScheduleDraft {
  kind: string
  amount: string
  unit: number
  calendarStyle: string
  weekday: number
  selectedDays: number[]
  monthDay: number
  minuteStep: number
  hour: number
  minute: number
  at: number
  expression: string
  zone: string
  original: RoutineTrigger[]
}

export const emptyDraft = (): RoutineScheduleDraft => ({
  kind: 'cron',
  amount: '1',
  unit: 3600,
  calendarStyle: 'daily',
  weekday: 1,
  selectedDays: [],
  monthDay: 1,
  minuteStep: 15,
  hour: 9,
  minute: 0,
  at: 0,
  expression: '',
  zone: '',
  original: [],
})

export const sameDraft = (a: RoutineScheduleDraft | null, b: RoutineScheduleDraft | null) => !!a && !!b && JSON.stringify(a) === JSON.stringify(b)

export interface RoutineSchedulePreview {
  draft: RoutineScheduleDraft
  triggers: RoutineTrigger[]
  summary: string
  nextRunAt?: number | null
  warning?: string | null
}

/**
 * The Repeat choices: the host's calendar styles the editor offers. A schedule in any other
 * style (every few minutes, several days, monthly) opens as Custom, its cron as written.
 */
export const repeatChoices = [
  { id: 'hourly', label: 'Hourly' },
  { id: 'daily', label: 'Daily' },
  { id: 'weekdays', label: 'Weekdays' },
  { id: 'weekly', label: 'Weekly' },
  { id: 'custom', label: 'Custom' },
] as const

export type RepeatChoice = (typeof repeatChoices)[number]['id']

export const repeatChoice = (style: string): RepeatChoice => repeatChoices.find((c) => c.id === style)?.id ?? 'custom'

const weekdayKey = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'] as const
const twoDigits = (n: number) => String(n).padStart(2, '0')

/**
 * The line under the schedule fields. The host's cron sentence is English, so this is
 * built from the draft and translated with the same words as the fields above it.
 */
export function scheduleCaption(schedule: RoutineScheduleDraft, tr: (key: string) => string): string {
  const time = `${twoDigits(schedule.hour)}:${twoDigits(schedule.minute)}`
  const zone = schedule.zone
  switch (schedule.calendarStyle) {
    case 'hourly':
      return `${tr('Hourly')} · :${twoDigits(schedule.minute)} · ${zone}`
    case 'daily':
      return `${tr('Daily')} · ${time} · ${zone}`
    case 'weekdays':
      return `${tr('Weekdays')} · ${time} · ${zone}`
    case 'weekly':
      return `${tr('Weekly')} · ${tr(weekdayKey[schedule.weekday] ?? 'Mon')} · ${time} · ${zone}`
    default: {
      const expression = schedule.expression.trim()
      return expression ? `${expression} · ${zone}` : zone
    }
  }
}

/** The cron the host compiled for a checked schedule, to start Custom from the same times. */
export const compiledCron = (preview: RoutineSchedulePreview | null) => {
  const [trigger] = preview?.triggers ?? []
  return trigger?.type === 'cron' ? (trigger.expression ?? null) : null
}

/** A timeout in seconds as people say it ("1 hour", "30 minutes", "90 seconds"); other text as typed. */
export function durationText(text: string, locale = 'en') {
  const value = text.trim()
  if (!/^\d+$/.test(value) || Number(value) === 0) return `${value}s`
  const seconds = Number(value)
  const unit = seconds % 3600 === 0 ? 'hour' : seconds % 60 === 0 ? 'minute' : 'second'
  const amount = unit === 'hour' ? seconds / 3600 : unit === 'minute' ? seconds / 60 : seconds
  return new Intl.NumberFormat(locale, { style: 'unit', unit, unitDisplay: 'long' }).format(amount)
}

/** When it runs: each schedule line through `tr`, joined. */
export const scheduleLine = (routine: Routine, tr: (text: string) => string) => routine.triggerDescriptions.map((line) => tr(line)).join(' · ')

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e))
