// What a chat is carrying: occupancy, last turn's cache, and the folds `sessionContext` returns.
// The host owns the numbers; a client draws them. Counts stay on the computer.

import { compactCount } from './compact-count.ts'

/** How full a conversation is: the same pair a thread's work row already carries. */
export interface ContextOccupancy {
  used: number
  size: number
}

/** Last turn's cache, as the host keeps it. Counts stay on the computer. */
export interface TurnUsage {
  at: number
  inputTokens: number
  cachedReadTokens: number
  cachedWriteTokens: number
  outputTokens: number
  /** `read`, `cold` or `none`. */
  cache: string
  hitRate: number | null
}

/** The live cache TTL of the bot's current session. */
export interface CacheTtlHead {
  warmFor: number | null
  coldAfter: number | null
  source: string | null
}

/** One occupancy point of a session. */
export interface OccupancyPoint {
  at: number
  used: number
  size: number
}

/** One event that changed the window. */
export interface ContextEvent {
  at: number
  kind: string
  usedBefore: number | null
  sizeBefore: number | null
  usedAfter: number | null
  sizeAfter: number | null
  cache: string | null
}

/** One path the agent touched. */
export interface FileActivity {
  path: string
  read: number
  written: number
  searched: number
  added: number
  removed: number
  incomplete: boolean
}

/** One command the agent ran. */
export interface CommandExecution {
  title: string | null
  status: string | null
  command: string | null
  durationMs: number | null
  incomplete: boolean
  at: number
}

/** One row of a bot's family: its chat, or one of its threads. */
export interface FamilyRow {
  id: string
  kind: string
  name: string | null
  status: string | null
  context: ContextOccupancy | null
}

/** What a Context sheet shows, from `sessionContext`. */
export interface SessionContext {
  occupancy: ContextOccupancy | null
  lastTurn: TurnUsage | null
  sessionHitRate: number | null
  ttl: CacheTtlHead | null
  compactions: number | null
  snapshotBytes: number | null
  compaction: number | null
  rebasePending: boolean
  cache: string
  series: OccupancyPoint[]
  events: ContextEvent[]
  files: FileActivity[]
  commands: CommandExecution[]
  family: FamilyRow[]
}

/** One day's tokens of a range. */
export interface UsageInsightDay {
  day: number
  turns: number
  cachedReadTokens: number
  cachedWriteTokens: number
  inputTokens: number
  outputTokens: number
  billedInput: number
}

/** Tokens and cache of a range, from `usageInsight`. */
export interface UsageInsight {
  days: number
  turns: number
  knownTurns: number
  cachedReadTokens: number
  cachedWriteTokens: number
  inputTokens: number
  outputTokens: number
  billedInput: number
  hitRate: number | null
  byDay: UsageInsightDay[]
}

const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)
const int = (v: unknown, fallback = 0): number => num(v) ?? fallback
const text = (v: unknown): string | null => (typeof v === 'string' ? v : null)

/** Occupancy from the wire: left out when it doesn't read or has no window. */
export function occupancyOf(raw: unknown): ContextOccupancy | null {
  if (!raw || typeof raw !== 'object') return null
  const { used, size } = raw as { used?: unknown; size?: unknown }
  return typeof used === 'number' && typeof size === 'number' && size > 0 ? { used, size } : null
}

/** Last turn from the wire; null when the host sent none. */
export function turnUsageOf(raw: unknown): TurnUsage | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  return {
    at: int(r.at),
    inputTokens: int(r.inputTokens),
    cachedReadTokens: int(r.cachedReadTokens),
    cachedWriteTokens: int(r.cachedWriteTokens),
    outputTokens: int(r.outputTokens),
    cache: typeof r.cache === 'string' ? r.cache : 'none',
    hitRate: num(r.hitRate),
  }
}

/** The live cache TTL; null when the host sent none. */
export function cacheTtlOf(raw: unknown): CacheTtlHead | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  return { warmFor: num(r.warmFor), coldAfter: num(r.coldAfter), source: text(r.source) }
}

/** The cache in words: a phrase to look up. */
export function cacheLine(cache: string | undefined): string {
  switch (cache) {
    case 'read':
      return 'Cache read'
    case 'cold':
      return 'Cache cold'
    default:
      return 'No cache reading'
  }
}

/** Billed input in a few characters: `176k`. */
export function billedLine(insight: UsageInsight): string {
  return compactCount(insight.billedInput)
}

function occupancyPointOf(raw: unknown): OccupancyPoint | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  const at = num(r.at)
  const used = num(r.used)
  const size = num(r.size)
  return at !== null && used !== null && size !== null ? { at, used, size } : null
}

function contextEventOf(raw: unknown): ContextEvent | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  if (typeof r.kind !== 'string') return null
  return {
    at: int(r.at),
    kind: r.kind,
    usedBefore: num(r.usedBefore),
    sizeBefore: num(r.sizeBefore),
    usedAfter: num(r.usedAfter),
    sizeAfter: num(r.sizeAfter),
    cache: text(r.cache),
  }
}

function fileActivityOf(raw: unknown): FileActivity | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  if (typeof r.path !== 'string') return null
  return {
    path: r.path,
    read: int(r.read),
    written: int(r.written),
    searched: int(r.searched),
    added: int(r.added),
    removed: int(r.removed),
    incomplete: r.incomplete === true,
  }
}

function commandExecutionOf(raw: unknown): CommandExecution | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  return {
    title: text(r.title),
    status: text(r.status),
    command: text(r.command),
    durationMs: num(r.durationMs),
    incomplete: r.incomplete === true,
    at: int(r.at),
  }
}

function familyRowOf(raw: unknown): FamilyRow | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  if (typeof r.id !== 'string') return null
  return {
    id: r.id,
    kind: typeof r.kind === 'string' ? r.kind : 'chat',
    name: text(r.name),
    status: text(r.status),
    context: occupancyOf(r.context),
  }
}

function listOf<T>(raw: unknown, of: (item: unknown) => T | null): T[] {
  return Array.isArray(raw) ? raw.flatMap((item) => {
    const row = of(item)
    return row ? [row] : []
  }) : []
}

/** Lenient: a host that is a little newer or older still yields a usable sheet. */
export function normalizeSessionContext(raw: unknown): SessionContext {
  const r = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {}
  return {
    occupancy: occupancyOf(r.occupancy),
    lastTurn: turnUsageOf(r.lastTurn),
    sessionHitRate: num(r.sessionHitRate),
    ttl: cacheTtlOf(r.ttl),
    compactions: num(r.compactions),
    snapshotBytes: num(r.snapshotBytes),
    compaction: num(r.compaction),
    rebasePending: r.rebasePending === true,
    cache: typeof r.cache === 'string' ? r.cache : 'none',
    series: listOf(r.series, occupancyPointOf),
    events: listOf(r.events, contextEventOf),
    files: listOf(r.files, fileActivityOf),
    commands: listOf(r.commands, commandExecutionOf),
    family: listOf(r.family, familyRowOf),
  }
}

function usageInsightDayOf(raw: unknown): UsageInsightDay | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  const cachedReadTokens = int(r.cachedReadTokens)
  const cachedWriteTokens = int(r.cachedWriteTokens)
  const inputTokens = int(r.inputTokens)
  return {
    day: int(r.day),
    turns: int(r.turns),
    cachedReadTokens,
    cachedWriteTokens,
    inputTokens,
    outputTokens: int(r.outputTokens),
    billedInput: num(r.billedInput) ?? cachedReadTokens + cachedWriteTokens + inputTokens,
  }
}

/** Lenient totals of a range. */
export function normalizeUsageInsight(raw: unknown): UsageInsight {
  const r = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {}
  return {
    days: int(r.days, 7),
    turns: int(r.turns),
    knownTurns: int(r.knownTurns),
    cachedReadTokens: int(r.cachedReadTokens),
    cachedWriteTokens: int(r.cachedWriteTokens),
    inputTokens: int(r.inputTokens),
    outputTokens: int(r.outputTokens),
    billedInput: int(r.billedInput),
    hitRate: num(r.hitRate),
    byDay: listOf(r.byDay, usageInsightDayOf),
  }
}
