import type { BotStatus, Entry, UsageProvider } from './models'

// The notch island: a black shape at the top of the screen (in the notch on a
// MacBook) that shows working bots and takes approvals. The chat window owns the stores and
// sends an `IslandSummary`; the island window only draws it (main/island.ts, views/island/).

/** One tool call in a bot's ticker. */
export interface IslandStep {
  title: string
  /** The ACP tool kind: execute | edit | read | search | fetch | … */
  kind: string
}

/** A final agent reply in a bot's own chat. */
export interface IslandReply {
  rev?: number
  id: string
  text: string
}

export interface IslandFailure {
  id: string
  rev: number
  text: string
}

export interface IslandRoomFailure extends IslandFailure {
  roomRef: string
}

/** One bot as the island shows it (`ref` = computerId/botId). */
export interface IslandBot {
  customIcon?: import('./custom-icons').CustomIcon
  ref: string
  name: string
  shape: string
  /** Its avatar palette id. */
  color: string
  /** How it stands outside its chat (`outsideStatus`): what its face, badge and dot show, and whether the island
   * counts it. A `BotStatus`, or a newer one this app doesn't know. */
  status: BotStatus | string
  /** Its chat's status from the event stream, null until observed. */
  chat: BotStatus | string | null
  /** The status the old notice path used, when it differs from the stream. */
  rosterChat?: string
  /** True while the bot's running turn talks in another conversation (e.g. a group room). */
  away?: boolean
  awayRev?: number
  staleAwayPreview?: { fromRev: number; expiresAt: number }
  /** Live replies since the last summary. Older hosts use the transcript fallback. */
  completions?: IslandReply[]
  removedCompletionIds?: string[]
  hiddenCompletionIds?: string[]
  /** One group of forwarded reply IDs per buffered hide not already counted by the sender. */
  bufferedHideCompletionGroups?: string[][]
  directFailures?: IslandFailure[]
  removedDirectFailureIds?: string[]
  roomFailures?: IslandRoomFailure[]
  /** The newest final reply on a host that doesn't report completions. */
  reply?: IslandReply | null
  legacyStreamRev?: number
  /** The agent it runs, as the app names it ("Claude Code"). */
  backend: string
  /** Its working folder's name. */
  folder: string
  /** What it's doing, that it needs you, or its last message. */
  detail: string
  /** Its latest tool calls, oldest first (only while it works). */
  steps: IslandStep[]
  /** Why it stopped, when it failed. */
  error: string | null
  /** The error notice entry id of the failed own-chat turn, or null if not known. */
  errorId?: string | null
  errorRev?: number
}

export interface IslandOption {
  id: string
  label: string
  /** allow_once | allow_conversation | allow_always | reject_once | reject_always, or another the agent sent. */
  kind: string
}

/** A pending approval or choice card: the conversation holding it and the bot asking. A choice's options have kind
 *  `choice`. */
export interface IslandPermission {
  ref: string
  entryId: string
  bot: Pick<IslandBot, 'name' | 'shape' | 'color' | 'backend' | 'customIcon'>
  headline: string
  title: string
  options: IslandOption[]
  /** The option on its way to the host. */
  answering: string | null
}

export interface IslandSummary {
  bots: IslandBot[]
  roomRefs?: string[]
  /** A computer's epoch changes when its mirror is cleared, not on ordinary catch-up. */
  mirrorEpochs?: Record<string, number>
  permissions: IslandPermission[]
  /** This computer's plan limits by agent (Claude, Codex); the island shows each agent's login nearest a limit. */
  usage: UsageProvider[]
}

/** The display the island sits on: the notch's size in points, or null at a plain top edge. */
export interface IslandScreen {
  notch: { width: number; height: number } | null
}

/** The island's shape in its window, in points: the part that takes the mouse. */
export interface IslandRect {
  x: number
  y: number
  width: number
  height: number
}

/** One `NSScreen`: its frame's x and width, the safe area's top inset and the menu bar on each side of the notch. */
export interface NotchScreen {
  x: number
  width: number
  top: number
  left: number
  right: number
}

/** Closed shapes, then the open views (640 pt wide, under a header of tabs). */
export type IslandMode = 'hidden' | 'peek' | 'compact' | 'overview' | 'empty' | 'approval' | 'finished' | 'failed' | 'message' | 'usage'
/** The header's choice: `auto` shows what needs you first (an approval, a finished or failed bot). */
export type IslandTab = 'auto' | 'bots' | 'message' | 'usage'
/** A bot that just stopped, shown until it times out (done) or is dismissed (failed). */
export interface IslandNotice {
  kind: 'finished' | 'failed'
  ref: string
  roomRef?: string
  entryId?: string
  replyId?: string
  /** The fresh reply or failure text from the turn that just ended; never a stale chat preview. */
  text?: string | null
}

/** Per-bot turn baseline tracked across summaries so only fresh own-chat turns trigger a notice. */
export interface BotTurnState {
  chat: IslandBot['chat']
  rosterChat?: string
  away: boolean
  awayRev?: number
  completionIds?: ReadonlySet<string>
  roomFailureIds?: ReadonlySet<string>
  directFailureIds?: ReadonlySet<string>
  legacyStreamRev?: number
  baselineReplyId: string | null
  baselineErrorId: string | null
}

/** How long a bot that just finished stays in the island. */
export const FINISHED_MS = 5200
/** Extra room around the shape that still counts as on it, so a click at its edge is never lost. */
export const HIT_MARGIN = 8
/** The window holding the island: the largest shape fits, the rest is transparent and lets clicks through. */
export const PANEL = { width: 720, height: 300 }
/** The open island's width. */
export const OPEN_WIDTH = 640

/**
 * Every open view has the same height (for a 32 pt notch; a taller one adds its extra), so
 * switching tabs or alerts never moves the black shape: only what's inside changes.
 */
const OPEN_HEIGHT = 196
/** The resting bar at a plain top edge (no notch). */
const BAR = 26

/** Working or waiting on the user. */
export const inTurn = (status: string | null) => status === 'working' || status === 'needsYou'
/** The bot is at work, in its chat or in the background: what the island shows and counts, as the tray does. */
export const isActive = (b: Pick<IslandBot, 'status'>) => inTurn(b.status)
export const isOpenMode = (mode: IslandMode) => mode !== 'hidden' && mode !== 'peek' && mode !== 'compact'
/** Leaving the message tab hides its recording pill, so dictation still going there stops (keeping the words). */
export const stopsDictation = (from: IslandTab, to: IslandTab, dictating: boolean) => dictating && from === 'message' && to !== 'message'

export function islandMode(
  summary: IslandSummary,
  { open, peek, tab, deferred, notice }: { open: boolean; peek: boolean; tab: IslandTab; deferred: ReadonlySet<string>; notice: IslandNotice | null },
): IslandMode {
  if (!open) {
    // Alerts open the island by themselves.
    if (summary.permissions.some((p) => !deferred.has(p.entryId))) return 'approval'
    if (notice) return notice.kind
    if (peek) return 'peek'
    return summary.bots.some(isActive) ? 'compact' : 'hidden'
  }
  if (tab === 'message' || tab === 'usage') return tab
  if (tab === 'auto') {
    if (summary.permissions.length) return 'approval'
    if (notice) return notice.kind
  }
  return summary.bots.some(isActive) ? 'overview' : 'empty'
}

/** The indicated final reply, or the newest one on hosts without a completion id. */
export function islandReply(
  entries: readonly Entry[],
  formatPreview: (text: string) => string = (t) => t,
  replyId?: string,
): IslandReply | null {
  const entry = entries.findLast((e) =>
    e.kind === 'agent' && e.data.final === true && !e.data.call && !e.data.removed && (replyId === undefined || e.id === replyId),
  )
  if (!entry) return null
  const raw =
    entry.data.text?.trim() ||
    entry.data.files?.map((f) => f.name).filter(Boolean).join(', ') ||
    entry.data.attachments?.map((a) => a.name).filter(Boolean).join(', ') ||
    entry.data.artifact?.title?.trim() ||
    ''
  return { id: entry.id, rev: entry.rev, text: raw ? formatPreview(raw) : '' }
}

/** Tool calls from the bot's active turn and conversation, never stale calls from an earlier chat turn. */
export function islandTurnSteps(
  bot: { id: string; status: string; workingChat?: string | null; startedAt?: number | null },
  ownEntries: readonly Entry[],
  workingEntries: readonly Entry[],
  limit: number,
  title: (data: Entry['data']) => string,
): IslandStep[] {
  if (!inTurn(bot.status)) return []
  const away = Boolean(bot.workingChat && bot.workingChat !== bot.id)
  const source = away ? workingEntries.filter((e) => e.data.author === bot.id) : ownEntries
  const since = bot.startedAt
  return source
    .filter((e) => e.kind === 'tool' && !e.data.removed && (since == null || e.createdAt >= since))
    .slice(-limit)
    .map((e) => ({ title: title(e.data), kind: e.data.toolKind ?? 'other' }))
}

/** Advances the per-bot turn baselines, preserving pre-turn ids while a turn is running. */
export function nextTurnStates(before: ReadonlyMap<string, BotTurnState> | null, bots: IslandBot[]): Map<string, BotTurnState> {
  const next = new Map<string, BotTurnState>()
  for (const b of bots) {
    const prev = before?.get(b.ref)
    const active = inTurn(b.chat)
    next.set(b.ref, {
      chat: b.chat,
      rosterChat: b.rosterChat,
      away: active && Boolean(b.away),
      awayRev: b.awayRev,
      completionIds: b.completions?.length ? new Set(b.completions.map((reply) => reply.id)) : prev?.completionIds,
      roomFailureIds: b.roomFailures?.length ? new Set(b.roomFailures.map((failure) => failure.id)) : prev?.roomFailureIds,
      directFailureIds: b.directFailures?.length ? new Set(b.directFailures.map((failure) => failure.id)) : prev?.directFailureIds,
      legacyStreamRev: b.legacyStreamRev,
      baselineReplyId: active && prev && prev.legacyStreamRev === b.legacyStreamRev ? prev.baselineReplyId : (b.reply?.id ?? null),
      baselineErrorId: active && prev ? prev.baselineErrorId : (b.errorId ?? null),
    })
  }
  return next
}

type TurnNotice = { notice: IslandNotice; rev?: number }

/** Fresh outcomes in each computer's timeline, oldest first within that timeline. */
export function transitions(before: ReadonlyMap<string, BotTurnState>, bots: IslandBot[]): IslandNotice[] {
  const byComputer = new Map<string, TurnNotice[]>()
  for (const bot of bots) {
    const [computerId] = bot.ref.split('/', 1)
    const notices = byComputer.get(computerId) ?? []
    notices.push(...noticesForBot(before.get(bot.ref), bot))
    byComputer.set(computerId, notices)
  }
  return [...byComputer.values()].flatMap(noticesByRevision)
}

function noticesForBot(prev: BotTurnState | undefined, bot: IslandBot): TurnNotice[] {
  const replies = bot.completions?.filter((reply) => !prev?.completionIds?.has(reply.id)) ?? []
  const ownTurn = prev && inTurn(prev.chat) && !prev.away
  const freshError = bot.errorId != null && bot.errorId !== prev?.baselineErrorId
  const room = bot.roomFailures?.filter(({ id }) => !prev?.roomFailureIds?.has(id)) ?? []
  const direct = bot.directFailures?.filter(({ id }) => !prev?.directFailureIds?.has(id)) ?? []
  const notices: TurnNotice[] = room.map(({ rev, roomRef, text }) => ({
    rev, notice: { kind: 'failed', ref: bot.ref, roomRef, text },
  }))
  for (const { id, rev, text } of direct) {
    notices.push({ rev, notice: { kind: 'failed', ref: bot.ref, entryId: id, text: text || null } })
  }
  if (bot.chat === 'failed' && (ownTurn || (replies.length && freshError))) {
    if (!direct.some(({ id }) => id === bot.errorId)) {
      notices.push({ rev: freshError ? bot.errorRev : undefined, notice: { kind: 'failed', ref: bot.ref, text: freshError ? bot.error : null } })
    }
    return notices
  }
  if (bot.completions === undefined && ownTurn && bot.chat === 'idle' && bot.legacyStreamRev === prev.legacyStreamRev
    && bot.reply && bot.reply.id !== prev.baselineReplyId) {
    notices.push({ rev: bot.reply.rev ?? 0, notice: { kind: 'finished', ref: bot.ref, text: bot.reply.text || null } })
  }
  for (const reply of replies) {
    const notice: IslandNotice = { kind: 'finished', ref: bot.ref, replyId: reply.id, text: reply.text || null }
    notices.push({ rev: reply.rev ?? 0, notice })
  }
  return notices
}

function noticesByRevision(notices: TurnNotice[]): IslandNotice[] {
  // Keep revisionless notices in their original slots.
  const ordered = notices.flatMap(({ rev, notice }) => rev === undefined ? [] : [{ rev, notice }])
    .sort((a, b) => a.rev - b.rev)
  let index = 0
  return notices.map(({ rev, notice }) => rev === undefined ? notice : ordered[index++]!.notice)
}

/** The bot in the big slot: one that needs you, else one working, else the first. */
export function focusOf(bots: IslandBot[]) {
  return bots.find((b) => b.status === 'needsYou') ?? bots.find(isActive) ?? bots[0] ?? null
}

/** The other bots, working and waiting first, at most `limit`. */
export function othersOf(bots: IslandBot[], focus: IslandBot | null, limit: number) {
  const rest = bots.filter((b) => b.ref !== focus?.ref)
  return [...rest.filter(isActive), ...rest.filter((b) => !isActive(b))].slice(0, limit)
}

/** The header's height: a taller notch pushes the content down so nothing sits behind the camera. */
export const contentTop = (screen: IslandScreen) => 36 + Math.max(0, (screen.notch?.height ?? 32) - 32)

/** The shape's size and bottom corner radius for `mode`. */
export function islandFrame(mode: IslandMode, screen: IslandScreen) {
  const notch = screen.notch
  const bar = notch?.height ?? BAR
  const closedRadius = notch ? 14 : bar / 2
  switch (mode) {
    case 'hidden':
      // At a plain top edge only a thin strip under the edge wakes it.
      return notch ? { width: notch.width, height: notch.height, radius: closedRadius } : { width: 160, height: 0, radius: 0 }
    case 'peek':
      return { width: notch ? notch.width + 64 : 120, height: bar, radius: closedRadius }
    case 'compact':
      return { width: notch ? notch.width + 104 : 240, height: bar, radius: closedRadius }
    default:
      return { width: OPEN_WIDTH, height: OPEN_HEIGHT + contentTop(screen) - 36, radius: 30 }
  }
}

/** The shape centered at the top of a `windowWidth`-wide window. */
export function islandRect(frame: { width: number; height: number }, windowWidth: number): IslandRect {
  return { x: (windowWidth - frame.width) / 2, y: 0, width: frame.width, height: frame.height }
}

/** The part of the window that takes the mouse: the shape with `HIT_MARGIN` around it, inside the window. */
export function hitRect(rect: IslandRect): IslandRect {
  if (rect.width <= 0) return { x: 0, y: 0, width: 0, height: 0 }
  const x = Math.max(0, Math.floor(rect.x - HIT_MARGIN))
  const y = Math.max(0, Math.floor(rect.y - HIT_MARGIN))
  return { x, y, width: Math.ceil(rect.x + rect.width + HIT_MARGIN) - x, height: Math.ceil(rect.y + rect.height + HIT_MARGIN) - y }
}

/** Whether a point in window coordinates is on the island. The window's top edge is the screen's, so above it counts too. */
export function hits(rect: IslandRect, x: number, y: number) {
  const r = hitRect(rect)
  return r.width > 0 && x >= r.x && x <= r.x + r.width && y <= r.y + r.height && (r.y === 0 || y >= r.y)
}

/** The notch of the display at `bounds`, from the screens `NSScreen` reports (same points and x axis). */
export function notchOf(screens: NotchScreen[], bounds: { x: number; width: number }) {
  const s = screens.find((s) => s.x === bounds.x && s.width === bounds.width && s.top > 0)
  const width = s ? s.width - s.left - s.right : 0
  return s && width > 0 ? { width, height: s.top } : null
}

/** The setting's name: a notch on the Mac, the top edge elsewhere. */
export const islandLabel = (platform: string) => (platform === 'darwin' ? 'Show in Notch' : 'Show at top of screen')
