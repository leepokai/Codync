// A host's `alert` event (host/src/remote/push.rs): a bot is done, needs you or failed. The same text a phone's push
// shows; the desktop app shows it as a system notification when its user turned that on (docs/design/push-and-live-activity.md).

export type AlertKind = 'done' | 'needsInput' | 'failed'

/** Which alerts this computer or bot receives (host `NotificationLevel`). */
export type NotificationLevel = 'all' | 'important' | 'needed'
/** This app's own setting: a level, or no notifications at all. */
export type DeviceLevel = NotificationLevel | 'off'

/** Whether an alert shows here. Hosts without levels omit rings and show every enabled alert. */
export const alertShows = (level: DeviceLevel, rings?: readonly NotificationLevel[]): boolean =>
  level !== 'off' && (rings === undefined || rings.includes(level))

/** This computer's choices, in the order every client lists them. */
export const DEVICE_LEVELS: { id: DeviceLevel; label: string; detail: string }[] = [
  { id: 'off', label: 'Off', detail: 'No alerts on this computer' },
  { id: 'all', label: 'All', detail: 'Every reply and report' },
  { id: 'important', label: 'Important', detail: "Results you're waiting for, and what needs you" },
  { id: 'needed', label: 'Only when needed', detail: 'Only questions, approvals and errors' },
]

/** A bot's choices: each device's own setting, or one level on all of them. */
export const BOT_LEVELS: { id: NotificationLevel | 'follow'; label: string; detail: string }[] = [
  { id: 'follow', label: 'Follow device', detail: "Each device's own setting" },
  ...DEVICE_LEVELS.filter((l): l is (typeof DEVICE_LEVELS)[number] & { id: NotificationLevel } => l.id !== 'off'),
]

export interface HostAlert {
  botId: string
  kind: AlertKind
  title: string
  body: string
  /** Which of `title` and `body` are Codync's own words: a bot's or a person's stay as written. None from an older host. */
  ours?: string[]
  /** A workflow step's alert: clicking it opens this workflow instead of the bot's chat. */
  workflowId?: string
  /** A thread's alert (`botId` is the bot whose thread it is, or the hidden box of threads without a bot): clicking it
   * opens the thread on the Threads page. */
  threadId?: string
  /** The levels that sound for it, the bot's own already applied; none from a host before levels. */
  rings?: NotificationLevel[]
}

/** What the chat window asks the main process to show: `ref` is the bot's `computerId/botId`. */
export interface DesktopAlert {
  ref: string
  kind: AlertKind
  title: string
  body: string
  workflowId?: string
  threadId?: string
  rings?: NotificationLevel[]
}

const KINDS: readonly AlertKind[] = ['done', 'needsInput', 'failed']

/** The event's `alert`, or null when it isn't one this app knows. */
export function parseAlert(raw: unknown): HostAlert | null {
  const a = raw as Partial<HostAlert> | null | undefined
  if (!a || typeof a.botId !== 'string' || typeof a.title !== 'string' || !KINDS.includes(a.kind as AlertKind)) return null
  const alert: HostAlert = { botId: a.botId, kind: a.kind as AlertKind, title: a.title, body: typeof a.body === 'string' ? a.body : '' }
  if (typeof a.workflowId === 'string') alert.workflowId = a.workflowId
  if (typeof a.threadId === 'string') alert.threadId = a.threadId
  if (Array.isArray(a.rings)) alert.rings = a.rings
  if (Array.isArray(a.ours)) alert.ours = a.ours
  return alert
}

/** An alert as shown: Codync's own words in the app's language. */
export function shownAlert({ ours = [], ...alert }: HostAlert, tr: (text: string) => string): Omit<HostAlert, 'ours'> {
  const shown = (field: 'title' | 'body') => (ours.includes(field) ? tr(alert[field]) : alert[field])
  return { ...alert, title: shown('title'), body: shown('body') }
}

/** An alert kind as analytics names it (`desktop_notification_opened`). */
export type AlertAnalyticsKind = 'done' | 'needs_input' | 'failed'

export const alertAnalyticsKind = (kind: AlertKind): AlertAnalyticsKind => (kind === 'needsInput' ? 'needs_input' : kind)
