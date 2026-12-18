/** A limit as the host has it (`limits.<key>` on a bot's row, `sessionWakes` in the network view): on or off, and its
 * number (docs/features/usage-limits.md#usage-brakes). */
export interface Limit {
  on: boolean
  at: number
}

/** How a limit's number reads: a usage percent, a count, minutes. */
export type LimitUnit = 'percent' | 'count' | 'minutes'

/** One limit the apps show: its switch's words, its stepper's label and scale (the host's `LimitKey::scale`). */
export interface LimitSpec {
  key: string
  title: string
  detail: string
  label: string
  unit: LimitUnit
  min: number
  max: number
  step: number
  /** Where it starts until the user moves it. */
  default: number
}

const spec = (key: string, title: string, detail: string, [min, max, step, def]: [number, number, number, number], unit: LimitUnit = 'count'): LimitSpec => ({
  key, title, detail, unit, min, max, step, default: def,
  label: unit === 'percent' ? 'Starts at' : unit === 'minutes' ? 'Every' : 'At most',
})

/** Slow down near usage limit and Pause bot-to-bot work near usage limit: flat fields of a bot's own
 * (`slowNearLimit`, `pauseNearLimit` and their percents), shown first in the same group. */
export const SLOW = spec('slowNearLimit', 'Slow down near usage limit', "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.", [50, 95, 5, 75], 'percent')
export const PAUSE = spec('pauseNearLimit', 'Pause bot-to-bot work near usage limit', "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.", [50, 95, 5, 90], 'percent')

/** A bot's limits near its agent's usage limit, after Slow down… and Pause bot-to-bot… (flat fields of their own). */
export const NEAR_USAGE: LimitSpec[] = [
  spec('backgroundNearLimit', 'Hold background work near usage limit', "Near the agent's usage limit, dreaming, the lead's scheduled check-ins and watchdog wake-ups wait. Off: they run at any usage.", [50, 95, 5, 75], 'percent'),
]

/** A bot's limits on work that runs on without the user. */
export const WITHOUT_YOU: LimitSpec[] = [
  spec('waitingRequests', 'Limit waiting requests to bots', "Refuse the bot's requests to other bots while this many wait to start.", [4, 100, 4, 16]),
  spec('waitingTasks', 'Limit waiting tasks', "The bot can't add more tasks to its box while this many wait to start.", [5, 100, 5, 20]),
  spec('threadMessages', 'Limit messages between threads', "One task's thread can't send the bot's other threads more than this many messages.", [5, 100, 5, 20]),
  spec('botRounds', 'Limit bot-to-bot rounds', 'How many times bots can pass a request back and forth before it stops.', [2, 50, 2, 8]),
  spec('followUpChain', 'Limit follow-ups in a row', 'After this many follow-ups in a row without a word from you, the bot stops and asks you.', [4, 100, 4, 24]),
  spec('waitingFollowUps', 'Limit waiting follow-ups', "The bot can't set more follow-ups while this many wait.", [2, 50, 2, 10]),
  spec('routineQueue', 'Limit queued routine runs', "A routine of this bot's refuses new runs while this many wait to start; a webhook tries again later.", [4, 100, 4, 16]),
  spec('createdBots', 'Limit bots it creates', "With Manage team on, the bot can't create more bots while this many made by it or by its bots are still there.", [5, 50, 5, 20]),
  spec('createdRoutines', 'Limit routines per change', 'With Manage team on, one change by the bot saves at most this many routines.', [5, 50, 5, 20]),
  spec('watchdogWakes', 'Space out watchdog wake-ups', 'Wake the bot for one stuck thread at most once in this long. Off: as often as the watchdog looks, every 5 minutes.', [15, 240, 15, 60], 'minutes'),
]

/** Allow the agent's own session messaging: a flat switch of a bot's own (`agentMessaging`), with no number, last in
 * Work without you (docs/features/bot-collaboration.md#the-agents-own-session-messaging). */
export const AGENT_MESSAGING = {
  title: "Allow the agent's own session messaging",
  detail: "The agent's own tools can message its other sessions on this computer, outside Codync, where you don't see them. Off: bots and threads talk only through Codync.",
}

/** A group's limits on its room turns. */
export const GROUP: LimitSpec[] = [
  spec('groupRounds', 'Limit rounds', 'A room turn stops after this many rounds of members answering each other. Off: it goes on until no one is asked.', [1, 10, 1, 3]),
  spec('groupReplies', 'Limit replies', 'A room turn stops after this many replies in all.', [2, 50, 2, 10]),
]

/** The computer's limit on a coding agent session's wakes by push (`setSessionWakes`): no bot's. */
export const SESSION_WAKES: LimitSpec = {
  ...spec('sessionWakes', 'Limit session wake-ups', 'A coding agent session on this computer is woken by new letters at most this many times an hour. Off: every letter can wake it.', [2, 60, 2, 12]),
  label: 'Per hour',
}

/** The specs of `specs` whose limit `limits` (a host's row) has: a host without one shows none. */
export const shown = (specs: LimitSpec[], limits: Record<string, Limit> | null | undefined) => specs.filter((s) => !!limits?.[s.key])

/** The limits a bot row carries: only well-formed entries; null from a host before them. */
export function normalizeLimits(raw: unknown): Record<string, Limit> | null {
  if (!raw || typeof raw !== 'object') return null
  const out: Record<string, Limit> = {}
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const v = value as Partial<Limit> | null
    if (v && typeof v.on === 'boolean' && typeof v.at === 'number') out[key] = { on: v.on, at: v.at }
  }
  return out
}

/** Every limit of a bot or group, off at its default: a host's row before the user changed any. */
export const defaultLimits = (): Record<string, Limit> =>
  Object.fromEntries([...NEAR_USAGE, ...WITHOUT_YOU, ...GROUP].map((s) => [s.key, { on: false, at: s.default }]))
