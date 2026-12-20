import { isChat, isGroup, isWorking, isWorkingIn, normalizeBot, unseen, type AccessRequest, type Bot, type CloudStatus, type Entry, type Hello, type PairingRequest } from '@shared/models'
import { isOutsideLoadedWindow, snapshotFloors } from '@shared/mirror-window'
import { clearsOnOpen } from '@shared/dot'
import { FINISHED_MS, type IslandBot } from '@shared/island'
import { HostClient, HostError, type HostEvent } from '../client/host-client'
import { FellBehindWatch, type FellBehind } from '../client/fell-behind'
import { fetchWorkflow, fetchWorkflowRun, fetchWorkflowStep, listWorkflows, workflowRuns } from '../views/workflows/api'
import { undoOnFailure } from '../lib/undo-on-failure'
import { BotMirror, type Connection } from './bot-mirror'
import { Artifacts } from './artifacts'
import { ComputerWatch } from './bot-computers'
import type { CallCue } from '@shared/calls'
import type { RelayAbsence, VersionRefusal } from '@shared/ipc'
import { refusalMismatch } from '@shared/compat'
import { analytics } from './analytics'
import { trNow } from '../lib/tr-now.ts'

const REFRESH_TIMEOUT = 20_000
const DROP_GRACE = 5000
const INITIAL_GRACE = 1000
const ACTION_PATIENCE = 20_000
const BOT_SNAPSHOT_TIMEOUT = 10_000
const MISMATCH_RECHECK = 30_000
/** The mismatch recheck while an update asked from here runs, so the notice leaves soon after. */
const UPDATE_RECHECK = 5_000
/** Raise when the app starts to need a field the rows it cached may lack (4: the work rows' `origin` and `dot`;
 *  5: a plan's `hold`, whose `sandbox` older apps left out of their copy). */
const MIRROR_FORMAT = 5

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const same = (a: Connection, b: Connection) => a.kind === b.kind && JSON.stringify(a) === JSON.stringify(b)
/** A computer the relay says isn't connected. */
const absent = (presence: RelayAbsence): Connection => ({ kind: 'computerOffline', lastSeen: null, waking: presence === 'waking' })

/** Each chat's entries that `keep` accepts; chats left empty go. */
function keptEntries(entries: Map<string, Entry[]>, keep: (e: Entry) => boolean) {
  const kept = new Map<string, Entry[]>()
  for (const [id, list] of entries) {
    const rest = list.filter(keep)
    if (rest.length) kept.set(id, rest)
  }
  return kept
}

/**
 * The mirror format and the host's store schema (its version on a host that sends none): updates of the app or
 * the host that keep both keep the cached copy and its cursor.
 */
function syncStamp(hello: Hello) {
  return `${MIRROR_FORMAT}:${hello.schema == null ? hello.version : `schema ${hello.schema}`}`
}

export interface EventStream {
  readonly client: HostClient
  readonly hostId: string
  readonly computerId?: string
  readonly rev: number
  readonly hasCatchUpCount: boolean
  caughtUp: boolean
}

interface ReplayedSend {
  entry: Entry
  findLocal: (entry: Entry) => Entry | undefined
}

interface PendingCompletion {
  id: string
  rev: number
  expiresAt: number
  entry?: Entry
  replayConfirmed?: boolean
  stage?: 'published' | 'removed' | 'hidden'
  bufferedHideRev?: number
}

interface StreamedIslandBot {
  bot: Bot
  previewHidden?: boolean
  staleAwayPreview?: IslandBot['staleAwayPreview']
}

function isDirectFailure(entry: Entry): boolean {
  const { author, call, side, stopReason, style } = entry.data
  return entry.kind === 'notice' && style === 'error' && !side && !call
    && (stopReason === 'error' || stopReason === 'start_failed') && (author == null || author === entry.botId)
}

/**
 * The link half of `BotStore`: the events stream (catch-up since `rev`, then live), connection
 * graces, waiting for the link before an action, and read acknowledgements.
 */
export class BotSync extends BotMirror {
  readonly artifacts = new Artifacts(() => this.changed())
  protected mirrorEpoch = 0
  private restoring = false
  /** Views showing a bot's other computers, told when one of them changed. */
  readonly computerWatch = new ComputerWatch()
  /** The calls in this app, by id: each hands what the computer tells its voice to its engine. */
  readonly callCues = new Map<string, (cue: CallCue) => void>()
  /** The newest cue each call heard (`CallCue.seq`), kept across engine switches: a replayed one isn't said again. */
  private readonly heardCues = new Map<string, number>()
  private finishRefresh: ((error?: Error) => void) | null = null
  private heldDrop: Connection | null = null
  private dropTimer: ReturnType<typeof setTimeout> | null = null
  private closeEvents: (() => void) | null = null
  private closePresence: (() => void) | null = null
  private eventsLoop = 0
  protected streamGeneration = 0
  private eventStream: EventStream | null = null
  private paused = false
  private rewound = false
  /** `window_fell_behind` went out. */
  private fellBehind = false
  private readonly fellBehindWatch = new FellBehindWatch()
  /** The `since` the current events connection asked for, and the per-bot floors snapshotted at its `hello`. */
  private requestedSince = 0
  private floors = new Map<string, number>()
  private replayRev = Infinity
  private catchUpLeft: number | null = null
  private readonly replaySendReceipts = new Map<string, ReplayedSend>()
  protected readonly deletedBotRevisions = new Map<string, number>()
  private readonly checkedBotDeletions = new Map<string, number>()
  private readonly completionsBeforeLive = new Set<string>()
  private readonly streamedCompletions = new Map<string, { rev: number; replyId?: string }>()
  private readonly publishedCompletions = new Map<string, { rev: number; replyId: string }>()
  private readonly completionHiddenThrough = new Map<string, number>()
  private readonly replayedCompletionBots = new Set<string>()
  private readonly explicitReplayReplies = new Map<string, string>()
  private readonly liveLegacyBots = new Set<string>()
  private readonly pendingRoomFailures = new Map<string, Map<string, Entry>>()
  private readonly pendingDirectFailures = new Map<string, Map<string, Entry>>()
  private readonly removedDirectFailures = new Map<string, Set<string>>()
  /** RPC snapshots can be ahead of the last turn state observed on the event stream. */
  private readonly streamedIslandBots = new Map<string, StreamedIslandBot>()
  private readonly directFailures = new Map<string, Entry>()
  /** A live completion stays available through a queued start for one notice window. */
  private readonly pendingCompletionReplies = new Map<string, Map<string, PendingCompletion>>()
  private readingViews = new Map<string, string>()

  get replayedThrough() { return this.replayRev }

  get syncEpoch() { return this.mirrorEpoch }

  protected get currentEventStream(): Readonly<EventStream> | null { return this.eventStream }

  protected deferReplayedSend(_entry: Entry, local: Entry, _hostId: string): ReplayedSend['findLocal'] {
    return (entry) => this.pendingSendFor(entry) === local ? local : undefined
  }

  protected afterEventCatchUp() {}

  protected afterBotEvent() {}

  completionIdsFor(bot: Bot): string[] | undefined {
    if (bot.hidden) return []
    if (bot.completionReplyId === undefined) {
      const live = this.catchUpLeft === null ? bot.rev > this.replayRev : this.liveLegacyBots.has(bot.id)
      return live ? undefined : []
    }
    const pending = this.pendingCompletionReplies.get(bot.id)
    if (!pending) return []
    const now = Date.now()
    const ids: string[] = []
    for (const [id, reply] of pending) {
      if (reply.stage === 'removed' || reply.stage === 'hidden') continue
      if (now >= reply.expiresAt) this.consumeCompletion(bot.id, id)
      else if (!reply.stage) ids.push(id)
    }
    return ids
  }

  retractedCompletionIdsFor(botId: string, reason: 'removed' | 'hidden'): string[] {
    const replies = this.pendingCompletionReplies.get(botId)
    return replies ? [...replies.values()].filter(({ stage }) => stage === reason).map(({ id }) => id) : []
  }

  bufferedHideCompletionGroupsFor(botId: string): string[][] | undefined {
    const replies = this.pendingCompletionReplies.get(botId)
    if (!replies) return undefined
    const groups = new Map<number, string[]>()
    for (const { id, bufferedHideRev } of replies.values()) {
      if (bufferedHideRev === undefined) continue
      const group = groups.get(bufferedHideRev) ?? []
      group.push(id)
      groups.set(bufferedHideRev, group)
    }
    return groups.size ? [...groups.values()] : undefined
  }

  acknowledgeOmittedCompletionRetractions(isEmitted: (botId: string) => boolean) {
    for (const [botId, replies] of this.pendingCompletionReplies) {
      if (isEmitted(botId)) continue
      for (const { id, stage } of replies.values()) {
        if (stage === 'hidden' || stage === 'removed') this.consumeCompletion(botId, id)
      }
    }
  }

  publishCompletion(botId: string, replyId: string) {
    const reply = this.pendingCompletionReplies.get(botId)?.get(replyId)
    if (!reply || reply.stage) return
    reply.entry = this.completionEntry(botId, replyId)
    reply.stage = 'published'
    reply.expiresAt = Date.now() + FINISHED_MS
    if (reply.replayConfirmed) analytics.track({ event: 'island_replayed_completion_confirmed' })
  }

  completionEntry(botId: string, replyId: string): Entry | undefined {
    const reply = this.pendingCompletionReplies.get(botId)?.get(replyId)
    if (reply?.stage === 'removed' || reply?.stage === 'hidden') return undefined
    const entry = this.entries.get(botId)?.find(({ id }) => id === replyId)
    const fetched = reply?.entry
    const latest = fetched && (!entry || fetched.rev > entry.rev) ? fetched : entry
    return latest?.data.removed ? undefined : latest
  }

  consumeCompletion(botId: string, replyId: string) {
    const pending = this.pendingCompletionReplies.get(botId)
    if (pending?.delete(replyId) && !pending.size) this.pendingCompletionReplies.delete(botId)
  }

  private noteRemovedCompletion(entry: Entry) {
    const { botId, id } = entry
    const reply = this.pendingCompletionReplies.get(botId)?.get(id)
    if (!entry.data?.removed || !reply || reply.stage === 'removed' || reply.stage === 'hidden') return
    if (Date.now() >= reply.expiresAt) return this.consumeCompletion(botId, id)
    const held = this.completionEntry(botId, id)
    if (held && held.rev > entry.rev) return
    if (reply.stage === 'published') {
      reply.stage = 'removed'
      return
    }
    this.consumeCompletion(botId, id)
    analytics.track({ event: 'island_removed_completion_discarded' })
  }

  protected discardCompletion(botId: string, hiddenRev?: number) {
    this.liveLegacyBots.delete(botId)
    this.replayedCompletionBots.delete(botId)
    if (hiddenRev === undefined) this.pendingCompletionReplies.delete(botId)
    else this.hideCompletionsBefore(botId, hiddenRev, 'roster')
    const streamed = this.streamedIslandBots.get(botId)
    if (streamed) streamed.previewHidden = true
  }

  private hideCompletionsBefore(botId: string, rev: number, source: 'roster' | 'buffered') {
    if (rev <= (this.completionHiddenThrough.get(botId) ?? -1)) return
    this.completionHiddenThrough.set(botId, rev)
    const now = Date.now()
    const forwarded: PendingCompletion[] = []
    let pendingDiscarded = false
    for (const reply of this.pendingCompletionReplies.get(botId)?.values() ?? []) {
      if (reply.rev >= rev || reply.stage === 'removed' || reply.stage === 'hidden') continue
      if (reply.stage === 'published') {
        reply.stage = 'hidden'
        forwarded.push(reply)
      } else {
        this.consumeCompletion(botId, reply.id)
        pendingDiscarded ||= now < reply.expiresAt
      }
    }
    if (source !== 'buffered') return
    if (pendingDiscarded) analytics.track({ event: 'island_buffered_hide_completion_discarded' })
    else for (const reply of forwarded) reply.bufferedHideRev = rev
  }

  private clearCompletions() {
    this.streamedCompletions.clear()
    this.publishedCompletions.clear()
    this.completionHiddenThrough.clear()
    this.replayedCompletionBots.clear()
    this.explicitReplayReplies.clear()
    this.pendingCompletionReplies.clear()
  }

  protected override putHostBot(bot: Bot): Bot {
    if (bot.hidden) {
      this.discardCompletion(bot.id, bot.rev)
      this.discardRoomFailures(bot.id)
      this.discardDirectFailure(bot.id)
    }
    return super.putHostBot(bot)
  }

  islandTurn(botId: string) {
    const streamed = this.streamedIslandBots.get(botId)
    if (!streamed || streamed.bot.hidden) return { chat: null, away: false }
    const { bot, staleAwayPreview } = streamed
    const entry = this.directFailures.get(botId)
    const away = isWorking(bot) && !isWorkingIn(bot, botId)
    const row = this.bots.get(botId)
    const current = !streamed.previewHidden && this.eventStream?.caughtUp && bot.rev > this.eventStream.rev && row?.rev === bot.rev
      && row.status === bot.status && row.lastAt === bot.lastAt && row.lastMessage === bot.lastMessage
    return {
      chat: bot.status,
      away,
      awayRev: current && away ? bot.rev : undefined,
      failure: bot.status === 'failed' && entry && entry.rev < bot.rev ? entry : undefined,
      staleAwayPreview: current ? staleAwayPreview : undefined,
    }
  }

  protected discardDirectFailure(botId: string) {
    this.directFailures.delete(botId)
    this.pendingDirectFailures.delete(botId)
    this.removedDirectFailures.delete(botId)
  }

  directFailuresFor(botId: string): Entry[] {
    return [...(this.pendingDirectFailures.get(botId)?.values() ?? [])]
  }

  consumeDirectFailure(botId: string, entryId: string) {
    const pending = this.pendingDirectFailures.get(botId)
    if (pending?.delete(entryId) && !pending.size) this.pendingDirectFailures.delete(botId)
  }

  removedDirectFailureIdsFor(botId: string): string[] {
    return [...(this.removedDirectFailures.get(botId) ?? [])]
  }

  consumeRemovedDirectFailure(botId: string, entryId: string) {
    const removed = this.removedDirectFailures.get(botId)
    if (removed?.delete(entryId) && !removed.size) this.removedDirectFailures.delete(botId)
  }

  private noteRemovedDirectFailure(entry: Entry) {
    if (!entry.data.removed || !isDirectFailure(entry)) return
    const { botId, id } = entry
    const latest = this.entries.get(botId)?.find((held) => held.id === id)
    if (latest && latest.rev > entry.rev) return
    const held = this.directFailures.get(botId)
    if (held?.id === id) this.directFailures.delete(botId)
    if (this.pendingDirectFailures.get(botId)?.has(id)) {
      this.consumeDirectFailure(botId, id)
      analytics.track({ event: 'island_removed_direct_failure_discarded' })
    }
    let removed = this.removedDirectFailures.get(botId)
    if (!removed) this.removedDirectFailures.set(botId, removed = new Set())
    removed.add(id)
  }

  private noteStreamedIslandBot(bot: Bot, live: boolean) {
    if (isGroup(bot)) return
    const streamed = this.streamedIslandBots.get(bot.id)
    const previous = streamed?.bot
    if (previous && bot.rev <= previous.rev) return
    const staleAwayPreview = live && previous && !streamed?.previewHidden ? this.staleAwayPreview(previous, bot) : undefined
    this.streamedIslandBots.set(bot.id, { bot, staleAwayPreview })
    if (bot.hidden) {
      this.discardDirectFailure(bot.id)
      return
    }
    const failure = this.directFailures.get(bot.id)
    if (bot.status === 'failed' && previous?.status !== 'failed' && failure && failure.rev < bot.rev) {
      let pending = this.pendingDirectFailures.get(bot.id)
      if (!pending) this.pendingDirectFailures.set(bot.id, pending = new Map())
      pending.set(failure.id, failure)
    }
    const sameActiveTurn = previous && isWorkingIn(previous, bot.id) && isWorkingIn(bot, bot.id) && bot.startedAt === previous.startedAt
    if (bot.status !== 'failed' && !sameActiveTurn) {
      this.directFailures.delete(bot.id)
      if (live && previous?.status === 'failed' && bot.startedAt != null && isWorkingIn(bot, bot.id)
        && failure && this.pendingDirectFailures.get(bot.id)?.has(failure.id)) {
        analytics.track({ event: 'island_direct_failure_retained' })
      }
    }
  }

  private staleAwayPreview(previous: Bot, bot: Bot): IslandBot['staleAwayPreview'] {
    const stream = this.eventStream
    if (!stream?.caughtUp || previous.rev <= stream.rev || previous.rev !== this.bots.get(bot.id)?.rev) return
    if (previous.hidden || !isWorking(previous) || isWorkingIn(previous, bot.id) || previous.startedAt == null
      || previous.completionReplyId !== null || bot.hidden || bot.status !== 'idle' || bot.completionReplyId !== null) return
    // The host prefixes user previews with “You: ”; the other nonempty chat previews are final replies.
    if (!bot.lastMessage?.trim() || bot.lastMessage.startsWith('You: ') || bot.lastMessage !== previous.lastMessage
      || bot.lastAt <= 0 || bot.lastAt !== previous.lastAt || bot.lastAt >= previous.startedAt) return
    return { fromRev: previous.rev, expiresAt: Date.now() + FINISHED_MS }
  }

  private noteDirectFailure(entry: Entry, live: boolean) {
    if (entry.data.removed || !isDirectFailure(entry)) return
    const bot = this.streamedIslandBots.get(entry.botId)?.bot
    const pending = this.directFailures.get(entry.botId)
    if (!bot || bot.hidden || this.bots.get(bot.id)?.hidden !== false || !isWorkingIn(bot, bot.id) || entry.rev <= bot.rev
      || (bot.startedAt != null && entry.createdAt < bot.startedAt)
      || entry.createdAt !== entry.updatedAt || pending?.id === entry.id
      || this.entries.get(bot.id)?.some(({ id }) => id === entry.id)) return
    if (live) this.directFailures.set(bot.id, entry)
    else if (pending && entry.rev > pending.rev && entry.createdAt >= pending.createdAt) {
      // A different terminal entry in catch-up supersedes the old error, but isn't live news.
      this.directFailures.delete(bot.id)
    }
  }

  roomFailuresFor(botId: string): Entry[] {
    return [...(this.pendingRoomFailures.get(botId)?.values() ?? [])]
  }

  consumeRoomFailure(botId: string, entryId: string) {
    const pending = this.pendingRoomFailures.get(botId)
    if (pending?.delete(entryId) && !pending.size) this.pendingRoomFailures.delete(botId)
  }

  protected discardRoomFailures(botId: string) {
    this.pendingRoomFailures.delete(botId)
    for (const [author, failures] of this.pendingRoomFailures) {
      for (const [id, entry] of failures) {
        if (entry.botId === botId) this.consumeRoomFailure(author, id)
      }
    }
  }

  private noteRoomFailure(entry: Entry, live: boolean) {
    const { author, style, stopReason } = entry.data
    if (!live || entry.kind !== 'notice' || style !== 'error' || !author || entry.data.removed) return
    if (stopReason !== 'error' && stopReason !== 'start_failed') return
    const room = this.bots.get(entry.botId)
    if (room?.kind !== 'group' || room.conversation || room.hidden || !room.members.includes(author)
      || this.bots.get(author)?.hidden !== false || this.entries.get(room.id)?.some((row) => row.id === entry.id)) return
    let pending = this.pendingRoomFailures.get(author)
    if (!pending) this.pendingRoomFailures.set(author, pending = new Map())
    if (!pending.has(entry.id)) pending.set(entry.id, entry)
  }

  private noteCompletion(bot: Bot, source: 'live' | 'catchUp' | 'legacyReplay', wasHidden: boolean, published?: boolean) {
    const replyId = bot.completionReplyId
    if (source === 'catchUp' && published === false) {
      if (replyId && !bot.hidden) this.explicitReplayReplies.set(bot.id, replyId)
      else this.explicitReplayReplies.delete(bot.id)
    }
    if (!replyId) return
    const live = source === 'live'
    const seenInReplay = this.completionsBeforeLive.has(replyId)
    if (!live) this.completionsBeforeLive.add(replyId)
    if (live && published !== undefined) {
      if (!published) return
      // A newer catch-up row must not eclipse earlier publications buffered in the live tail.
      const last = this.publishedCompletions.get(bot.id)
      if (bot.rev <= (this.completionHiddenThrough.get(bot.id) ?? -1)
        || (last && (bot.rev <= last.rev || replyId === last.replyId))) return
      this.publishedCompletions.set(bot.id, { rev: bot.rev, replyId })
      if (!bot.hidden && !wasHidden) {
        this.queueCompletion(bot, replyId, this.explicitReplayReplies.get(bot.id) === replyId ? 'explicit' : undefined)
      }
      return
    }
    const previous = this.streamedCompletions.get(bot.id)
    // Without an explicit publication, only the same row can confirm replay.
    const confirmsReplay = live && this.replayedCompletionBots.has(bot.id)
      && previous?.rev === bot.rev && previous.replyId === replyId
    if (!confirmsReplay && previous && (bot.rev <= previous.rev || replyId === previous.replyId)) return
    this.streamedCompletions.set(bot.id, { rev: bot.rev, replyId })
    this.replayedCompletionBots.delete(bot.id)
    if (bot.hidden) this.discardCompletion(bot.id)
    if (bot.hidden || wasHidden) return
    if (source === 'catchUp' && !seenInReplay) this.replayedCompletionBots.add(bot.id)
    if (live && (confirmsReplay || !seenInReplay)) this.queueCompletion(bot, replyId, confirmsReplay ? 'legacy' : undefined)
  }

  private queueCompletion({ id: botId, rev }: Bot, replyId: string, replay?: 'explicit' | 'legacy') {
    const pending = { id: replyId, rev, expiresAt: Date.now() + FINISHED_MS, replayConfirmed: replay === 'explicit' }
    let replies = this.pendingCompletionReplies.get(botId)
    if (!replies) this.pendingCompletionReplies.set(botId, replies = new Map())
    if (replies.has(replyId)) return
    replies.set(replyId, pending)
    if (replay === 'legacy') analytics.track({ event: 'island_replayed_completion_confirmed' })
    const stream = this.eventStream
    if (stream?.caughtUp) void this.readCompletion(stream.client, botId, pending)
  }

  private retryMissingCompletions(client: HostClient) {
    for (const [botId, replies] of this.pendingCompletionReplies) {
      if (this.bots.get(botId)?.hidden !== false) continue
      for (const pending of replies.values()) void this.readCompletion(client, botId, pending)
    }
  }

  private async readCompletion(client: HostClient, botId: string, pending: PendingCompletion) {
    if (pending.stage) return
    const remaining = pending.expiresAt - Date.now()
    if (remaining <= 0) return this.consumeCompletion(botId, pending.id)
    if (this.completionEntry(botId, pending.id)) return

    const generation = this.streamGeneration
    const current = () => generation === this.streamGeneration
      && this.pendingCompletionReplies.get(botId)?.get(pending.id) === pending
      && !pending.stage
      && Date.now() < pending.expiresAt
    try {
      const { entries } = await client.call<{ entries: Entry[] }>('history', { botId, entryId: pending.id, limit: 1 }, remaining)
      if (!current()) return
      const entry = entries.find((row) => row.id === pending.id && row.botId === botId)
      if (!entry) return
      if (entry.data?.removed) {
        this.noteRemovedCompletion(entry)
        this.changed()
        return
      }
      pending.entry = { ...entry, data: entry.data ?? {} }
      this.changed()
    } catch (error) {
      if (current()) console.warn('Could not read the completion reply', error)
    }
  }

  // MARK: lifecycle

  retire() {
    this.retired = true
    this.pendingBotDeletions.clear()
    this.clearCompletions()
    this.artifacts.reset()
    this.retireDrafts()
    this.stopTransport()
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.onRosterChanged = null
    this.onAlert = null
    this.onComputerChanged = null
    this.client = null
    this.selection = null
  }

  /** A store paused before it started (a window nobody looks at) connects on `resume`. */
  start() {
    if (!this.paused) this.restartStream()
  }

  restartStream() {
    if (this.retired) return
    this.paused = false
    this.stopTransport()
    if (this.connection.kind !== 'online') this.setConnection({ kind: 'connecting' })
    const transport = this.makeTransport()
    this.client = new HostClient(transport)
    this.hostRoute = transport.route ?? null
    // The relay says at once when the computer is away or on its way; a waiting call only says so when it gives up.
    this.closePresence = transport.onPresence?.((p) => this.setConnection(p === 'online' ? { kind: 'connecting' } : absent(p))) ?? null
    this.runEvents(this.client)
  }

  /**
   * Lets go of a cloud computer while nobody looks at the window, so it can sleep: the events stream stops and
   * the channel closes behind it. Its bots and chats stay; `resume` (or any action) reconnects, and until it has,
   * it reads as connecting rather than as it was (it may have gone to sleep meanwhile).
   */
  pause() {
    if (this.retired || this.paused) return
    this.paused = true
    this.stopTransport()
    this.connection = { kind: 'connecting' }
    this.changed()
  }

  resume() {
    if (this.paused) this.restartStream()
  }

  /** Manual refresh waits for the new stream to answer, independently of the online grace period. */
  refreshStream(): Promise<void> {
    if (this.retired) return Promise.resolve()
    this.restartStream()
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishRefresh?.(new Error(trNow('Connection timed out'))), REFRESH_TIMEOUT)
      this.finishRefresh = (error) => {
        clearTimeout(timer)
        this.finishRefresh = null
        if (error) reject(error)
        else resolve()
      }
    })
  }

  private stopTransport() {
    this.finishRefresh?.()
    this.eventsLoop++
    this.clearEventStream()
    this.closeEvents?.()
    this.closeEvents = null
    this.closePresence?.()
    this.closePresence = null
    if (this.dropTimer) clearTimeout(this.dropTimer)
    this.dropTimer = null
    this.heldDrop = null
  }

  private clearEventStream() {
    this.streamGeneration++
    this.artifacts.disconnect([...this.entries.values(), ...this.threadTranscripts.transcripts()])
    if (this.eventStream) {
      this.eventStream = null
      this.changed()
    }
    this.replaySendReceipts.clear()
  }

  /** Give initial connection failures a second to recover and online drops five seconds. */
  private setConnection(next: Connection) {
    const transient = next.kind === 'connecting' || next.kind === 'offline' || next.kind === 'computerOffline'
    const recovering = next.kind === 'online' && (this.connection.kind !== 'online' || this.heldDrop !== null)
    const initialFailure = this.connection.kind === 'connecting' && transient && next.kind !== 'connecting'
    if (transient && (this.connection.kind === 'online' || initialFailure)) {
      const grace = this.connection.kind === 'online' ? DROP_GRACE : INITIAL_GRACE
      this.heldDrop = next
      if (!this.dropTimer) {
        this.dropTimer = setTimeout(() => {
          this.dropTimer = null
          const held = this.heldDrop
          this.heldDrop = null
          if (held && !this.retired) {
            this.connection = held
            this.changed()
          }
        }, grace)
      }
      return
    }
    if (this.dropTimer) clearTimeout(this.dropTimer)
    this.dropTimer = null
    this.heldDrop = null
    if (!same(next, this.connection)) {
      this.connection = next
      this.changed()
    }
    if (recovering) for (const botId of new Set(this.readingViews.values())) this.markRead(botId)
  }

  /** Events (catch-up since `rev`, then live) for as long as the store lives. */
  private runEvents(client: HostClient) {
    const loop = ++this.eventsLoop
    let backoff = 1000
    const alive = () => loop === this.eventsLoop && !this.retired
    /** A version mismatch shows its notice (the computer counts as reached) and is checked again until it's gone. */
    const recheck = async () => {
      this.finishRefresh?.()
      this.setConnection({ kind: 'online' })
      await sleep(this.hostUpdateOffer.kind === 'updating' ? UPDATE_RECHECK : MISMATCH_RECHECK)
      void attempt()
    }
    const attempt = async () => {
      if (!alive()) return
      try {
        await this.refreshHello(client, loop)
        if (!alive()) return
        if (this.mismatch) return void await recheck()
        if (this.isLoopback) {
          try {
            this.accessRequests = (await client.call<{ requests: AccessRequest[] }>('accessRequests')).requests
          } catch (error) {
            console.warn('accessRequests failed', error)
          }
          try {
            this.pairingRequests = (await client.call<{ requests: PairingRequest[] }>('pairingRequests')).requests
          } catch (error) {
            console.warn('pairingRequests failed', error)
          }
          try {
            this.cloud = await client.call<CloudStatus>('cloudStatus')
          } catch (error) {
            console.warn('cloudStatus failed', error)
          }
          this.changed()
        }
        if (!alive()) return
        await new Promise<void>((resolve, reject) => {
          // A refetch the link cut short starts over: only one whole catch-up says what the computer still has.
          if (this.refetched) {
            if (this.restoring && this.requestedSince === 0) this.clearSyncedChats(0)
            this.refetchAll()
          }
          this.requestedSince = this.rev
          const knownRevAtSubscribe = this.latestHostRevision()
          // Keep restore evidence from before the fresh reads, and wait for a different host's mirror reset.
          if (!this.hostId || !this.hello?.hostId || this.hello.hostId === this.hostId) {
            this.artifacts.connect(client)
            this.changed()
          }
          this.floors = new Map()
          let ended = false
          this.fellBehindWatch.startCatchUp()
          this.closeEvents = client.events(
            this.requestedSince,
            'desktop',
            (event, stamp) => {
              if (!alive() || ended) return
              this.noteFellBehind(this.fellBehindWatch.take(stamp))
              this.setConnection({ kind: 'online' })
              backoff = 1000
              const finishedCatchUp = this.apply(event, knownRevAtSubscribe)
              // An event that restarted the stream leaves the refetch to the new one.
              if (!alive() || ended) return
              if (event.type === 'hello') {
                this.eventStream = { client, hostId: event.hostId, computerId: event.computerId, rev: event.rev, hasCatchUpCount: event.catchUp !== null, caughtUp: false }
                this.checkedBotDeletions.clear()
                if (event.catchUp === null) this.checkPendingBotDeletions()
              }
              this.finishRefresh?.()
              if (this.catchUpLeft === null ? event.type === 'hello' : finishedCatchUp) this.fellBehindWatch.endCatchUp()
              if (finishedCatchUp) this.finishRefetch()
              const stream = this.eventStream
              if (stream && !stream.caughtUp) {
                const caughtUp = stream.hasCatchUpCount ? finishedCatchUp : this.requestedSince === stream.rev || this.rev > stream.rev
                if (caughtUp) {
                  stream.caughtUp = true
                  this.checkPendingBotDeletions()
                  this.finishReplaySends()
                  this.retryMissingCompletions(stream.client)
                  this.afterEventCatchUp()
                }
              }
            },
            (error) => {
              if (ended) return
              ended = true
              if (alive()) this.clearEventStream()
              if (error) reject(error)
              else resolve()
            },
          )
        })
      } catch (error) {
        if (!alive()) return
        if (error instanceof HostError && (error.status === 401 || error.status === 403)) this.artifacts.reset()
        if (error instanceof HostError && error.versionRefusal) {
          this.noteVersionRefusal(error.versionRefusal)
          return void await recheck()
        }
        const message = error instanceof Error ? error.message : String(error)
        this.finishRefresh?.(new Error(message))
        this.setConnection(error instanceof HostError && error.presence ? absent(error.presence) : { kind: 'offline', message })
        if (error instanceof HostError && error.status === 401) return
      }
      if (!alive()) return
      await sleep(backoff)
      backoff = Math.min(backoff * 2, 20_000)
      void attempt()
    }
    void attempt()
  }

  /** Reported once per run for this computer: the window fell behind what the computer sends. */
  private noteFellBehind(told: FellBehind | null) {
    if (this.fellBehind || !told) return
    this.fellBehind = true
    analytics.track({ event: 'window_fell_behind', seconds: told.seconds, catch_up: told.catchUp })
  }

  /** Resubscribes from the current `rev` on the same link. */
  private restartEvents() {
    if (!this.client) return
    this.clearEventStream()
    this.closeEvents?.()
    this.runEvents(this.client)
  }

  private async refreshHello(client: HostClient, loop: number) {
    const epoch = ++this.iconsEpoch
    const h = await client.hello()
    if (this.retired || loop !== this.eventsLoop || epoch !== this.iconsEpoch) return
    const previous = this.hello
    if ((h.hostId && previous?.hostId && h.hostId !== previous.hostId)
      || (h.computerId && previous?.computerId && h.computerId !== previous.computerId)) this.artifacts.reset()
    this.iconsRevision = -1
    this.hello = h
    this.olderThreads.reset()
    if (h.workflows === true) void this.reloadWorkflowMirror()
    else this.workflows = []
    this.applyIcons(h.icons ?? {}, h.iconsRevision)
    this.noteSyncStamp(syncStamp(h))
    this.noteHostVersion({ version: h.version, minApp: h.minApp })
    if (this.isLoopback) this.updateComputer((c) => ({ ...c, name: h.name, device: h.device ?? c.device }))
    this.changed()
  }

  /** A copy synced under another mirror format or host schema may lack fields or hold rows a migration changed: fetch it all again, underneath what's shown. */
  private noteSyncStamp(stamp: string) {
    if (this.cacheStamp !== null && this.cacheStamp !== stamp) this.refetchAll()
    this.cacheStamp = stamp
  }

  /** The channel's handshake turned down for a version: the notice says which side to update (once reported per side). */
  private noteVersionRefusal(refusal: VersionRefusal) {
    const mismatch = refusalMismatch(this.appVersion, refusal, this.hostVersion?.version ?? null)
    if (mismatch.kind !== this.versionRefused?.kind) analytics.track({ event: 'channel_version_refused', needs: mismatch.kind === 'updateApp' ? 'app' : 'host' })
    this.versionRefused = mismatch
    this.changed()
  }

  private noteHostVersion(next: { version: string; minApp?: string | null }) {
    this.versionRefused = null
    if (this.hostVersion && this.hostVersion.version !== next.version) {
      // Another host: its update is done, and what the last one sent no longer says anything.
      this.rewound = false
      this.unreadable = false
      this.hostUpdate = null
    }
    this.hostVersion = next
  }

  protected latestHostRevision(): number {
    let latest = Math.max(this.rev, this.threadTranscripts.latestHostRevision())
    for (const bot of this.bots.values()) latest = Math.max(latest, bot.rev)
    for (const entries of this.entries.values()) {
      for (const entry of entries) {
        if (!entry.id.startsWith('local-')) latest = Math.max(latest, entry.rev)
      }
    }
    for (const { rev } of this.artifacts.byId.values()) latest = Math.max(latest, rev ?? 0)
    return latest
  }

  private apply(event: HostEvent, knownRevAtSubscribe: number) {
    const catchUpLeft = this.catchUpLeft
    const replaying = catchUpLeft !== null && catchUpLeft > 0
    const recoveringReplay = this.restoring && (replaying || catchUpLeft === null)
    if (event.type !== 'hello' && replaying) this.catchUpLeft = catchUpLeft - 1

    switch (event.type) {
      case 'icons':
        this.applyIcons(event.icons, event.iconsRevision)
        break
      case 'hello':
        this.replayRev = event.rev
        this.catchUpLeft = event.catchUp
        this.replaySendReceipts.clear()
        this.deletedBotRevisions.clear()
        this.completionsBeforeLive.clear()
        this.replayedCompletionBots.clear()
        this.explicitReplayReplies.clear()
        this.liveLegacyBots.clear()
        if (this.hostId && this.hostId !== event.hostId) this.resetMirror(event.hostId)
        else if (!this.hostId && this.hello?.hostId && this.hello.hostId !== event.hostId) this.artifacts.reset()
        else if (this.hostId === event.hostId && event.rev < knownRevAtSubscribe) {
          this.restoring = true
          this.clearSyncedChats(event.rev)
          this.refetchAll()
          this.scheduleSave()
          this.restartEvents()
          return false
        }
        for (const { id, rev, completionReplyId } of this.bots.values()) {
          // A settings reply can be ahead of the event cursor.
          if (completionReplyId === undefined || rev > this.rev) continue
          const previous = this.streamedCompletions.get(id)
          if (previous && previous.rev > rev) continue
          const replyId = completionReplyId ?? previous?.replyId
          this.streamedCompletions.set(id, { rev, replyId })
          if (replyId) this.completionsBeforeLive.add(replyId)
        }
        this.hostId = event.hostId
        this.artifacts.connect(this.client)
        if (event.icons) this.applyIcons(event.icons)
        this.usage = event.usage
        this.screen = event.screen
        this.setNetwork(event.network)
        // A run that ended while this app was away is no news: only changes seen live are.
        this.resyncAgentSetups(event.agentSetups ?? [])
        this.runsSetups = event.agentSetups !== null
        if (this.hello) this.hello = { ...this.hello, workflows: event.workflows }
        if (event.workflows) void this.reloadWorkflowMirror()
        else this.workflows = []
        if (event.rev < this.rev) this.rev = 0
        this.floors = snapshotFloors(this.entries, this.rev === 0 ? 0 : this.requestedSince)
        // botComputers events aren't replayed: a change while the link was down sent none, so open pages read again.
        this.computerWatch.tellAll()
        break
      case 'bot': {
        const bot = event.bot
        const previous = this.bots.get(bot.id)
        const deletionRev = this.deletedBotRevisions.get(bot.id)
        const previousRev = previous?.rev ?? deletionRev
        this.bump(bot.rev)
        if (deletionRev !== undefined && bot.rev <= deletionRev) break
        const pending = this.pendingBotDeletions.get(bot.id)
        if (pending !== undefined && bot.rev > pending) this.pendingBotDeletions.delete(bot.id)
        const live = catchUpLeft === null ? bot.rev > this.replayRev : !replaying
        this.noteStreamedIslandBot(bot, live)
        this.noteCompletion(bot, live ? 'live' : replaying ? 'catchUp' : 'legacyReplay', previous?.hidden === true, event.completionPublished)
        if ((catchUpLeft === 0 || recoveringReplay || deletionRev !== undefined) &&
          previousRev !== undefined && bot.rev <= previousRev) {
          if (live && bot.hidden && event.completionPublished !== undefined && bot.rev > this.requestedSince) {
            this.hideCompletionsBefore(bot.id, bot.rev, 'buffered')
          }
          break
        }
        if (catchUpLeft === 0 && bot.completionReplyId === undefined && !bot.hidden) this.liveLegacyBots.add(bot.id)
        this.putHostBot(bot)
        this.afterBotEvent()
        this.onRosterChanged?.()
        if (unseen(bot) > 0) this.acknowledgeVisible(bot.id)
        // A thread on screen whose row says something new (never amber: answering is what clears that).
        for (const task of bot.work) if (task.thread && clearsOnOpen(task.dot)) this.acknowledgeVisible(task.thread)
        break
      }
      case 'botDeleted': {
        const { id, rev } = event
        const previous = this.bots.get(id)
        const deleted = this.deletedBotRevisions.get(id)
        this.bump(rev)
        const turn = this.streamedIslandBots.get(id)?.bot
        if ((turn && rev <= turn.rev) || (deleted !== undefined && rev <= deleted)) break
        if (previous && rev < previous.rev) {
          // Unrelated writes can mask a restore that discarded the newer settings reply.
          if (rev > Math.max(this.pendingBotDeletions.get(id) ?? -1, this.checkedBotDeletions.get(id) ?? -1)) {
            this.pendingBotDeletions.set(id, rev)
            void this.checkBotDeletion(id, rev)
          }
          break
        }
        if ((catchUpLeft === 0 || recoveringReplay) && rev === previous?.rev) break
        this.applyBotDeletion(id, rev, recoveringReplay ? 'replay' : 'event')
        break
      }
      case 'entry': {
        this.noteRemovedCompletion(event.entry)
        this.noteRemovedDirectFailure(event.entry)
        // Old entries re-stamped by the host (new rev) belong to history paging, not the live window.
        if (!this.isBelowFloor(event.entry)) {
          const live = catchUpLeft === null ? event.entry.rev > this.replayRev : !replaying
          this.noteRoomFailure(event.entry, live)
          this.noteDirectFailure(event.entry, live)
          this.applyEntry(event.entry)
        }
        this.bump(event.entry.rev)
        this.acknowledgeVisible(event.entry.botId, event.entry)
        break
      }
      case 'threadEntry':
        this.applyThreadEntry(event.thread, event.entry)
        this.bump(event.entry.rev)
        this.acknowledgeVisible(event.thread, event.entry)
        break
      case 'usage':
        this.usage = event.usage
        break
      case 'models':
        this.keepModels(event.backend, event.loginProfile, event.models)
        break
      case 'alert':
        // A thread's alert is no news while that thread is on screen; a chat's, while that chat is.
        if (!this.isReading(event.alert.threadId ?? event.alert.botId)) this.onAlert?.(event.alert)
        break
      case 'artifact':
        this.artifacts.applyEvent(event.artifact)
        break
      case 'screen':
        this.screen = event.screen
        break
      case 'accessRequests':
        this.accessRequests = event.requests
        break
      case 'pairingRequests':
        this.pairingRequests = event.requests
        break
      case 'cloud':
        this.cloud = event.cloud
        break
      case 'name':
        this.setHostName(event.name)
        break
      case 'autoOrder':
        this.showAutoOrder(event.enabled)
        break
      case 'botThreadStatus':
        this.showBotThreadStatus(event.enabled)
        break
      case 'autoResend':
        this.showAutoResend(event.enabled)
        break
      case 'threadKeepDays':
        this.showThreadKeepDays(event.days)
        // Sent once the computer deleted threads, the choice the same or not: list them again.
        this.olderThreads.reset()
        break
      case 'network':
        this.setNetwork(event.network)
        break
      case 'botComputers':
        this.computerWatch.tell(event.botId)
        break
      case 'agentSetups':
        if (this.applyAgentSetups(event.setups)) this.setupFinished()
        break
      case 'call': {
        const { cue } = event
        const hear = this.callCues.get(cue.call)
        if (!hear || cue.seq <= (this.heardCues.get(cue.call) ?? 0)) break
        this.heardCues.set(cue.call, cue.seq)
        hear(cue)
        break
      }
      case 'resync':
        this.restartEvents()
        if (this.hello?.workflows === true) void this.loadWorkflowSummaries()
        break
      case 'workflow':
        this.ingestWorkflow(event)
        break
      case 'undecodable':
        // Never skip past data we couldn't read: rewind once and fetch everything again.
        if (!this.rewound) {
          this.rewound = true
          this.refetchAll()
          this.restartEvents()
        } else if (!this.unreadable) {
          this.unreadable = true
          if (this.mismatch) this.restartEvents()
        }
        break
    }
    this.changed()
    this.scheduleSave()
    if (this.catchUpLeft === null) return this.restoring ? this.rev > this.replayRev : event.type === 'hello'
    return (event.type === 'hello' || replaying) && this.catchUpLeft === 0
  }

  protected applyThreadEntry(threadId: string, entry: Entry) {
    this.mergeThread(threadId, [entry])
  }

  private applyEntry(entry: Entry) {
    const stream = this.eventStream
    const local = stream ? this.pendingSendFor(entry) : undefined
    if (stream && !stream.caughtUp) {
      const receipt = this.replaySendReceipts.get(entry.id)
      if (receipt) {
        if (entry.rev >= receipt.entry.rev) receipt.entry = entry
        return
      }
      if (local) {
        this.replaySendReceipts.set(entry.id, { entry, findLocal: this.deferReplayedSend(entry, local, stream.hostId) })
        return
      }
    }
    this.upsert(entry, local)
  }

  private checkPendingBotDeletions() {
    for (const [id, rev] of this.pendingBotDeletions) void this.checkBotDeletion(id, rev)
  }

  private async checkBotDeletion(id: string, rev: number) {
    const stream = this.eventStream
    // Let counted catch-up supersede a cached deletion before looking it up.
    if (!stream || (stream.hasCatchUpCount && !stream.caughtUp) || rev <= (this.checkedBotDeletions.get(id) ?? -1)) return
    this.checkedBotDeletions.set(id, rev)
    const heldRev = this.bots.get(id)?.rev
    const current = () => this.eventStream === stream && this.pendingBotDeletions.get(id) === rev
    try {
      const bot = await this.readBotSnapshot(stream.client, stream.hostId, id)
      if (!current() || bot === undefined) return
      this.pendingBotDeletions.delete(id)
      this.scheduleSave()
      if (bot !== null || this.bots.get(id)?.rev !== heldRev) return
      this.applyBotDeletion(id, rev, this.restoring ? 'replay' : 'confirmed')
      analytics.track({ event: 'stale_bot_removed_after_deletion' })
      this.changed()
    } catch (error) {
      if (current()) console.warn('Could not confirm the bot deletion', error)
    }
  }

  /** Null is confirmed absence; undefined is an inconclusive snapshot. */
  protected async readBotSnapshot(client: HostClient, hostId: string, botId: string): Promise<Bot | null | undefined> {
    try {
      const res = await client.call<{ hostId: string; bot: Bot | null }>('getBot', { botId }, BOT_SNAPSHOT_TIMEOUT)
      if (res?.hostId !== hostId) return
      return res.bot === null ? null : res.bot?.id === botId ? normalizeBot(res.bot) : undefined
    } catch (error) {
      if (!(error instanceof HostError) || error.message !== 'unknown method') throw error
    }
    let close: (() => void) | undefined
    let timeout: ReturnType<typeof setTimeout> | undefined
    try {
      return await new Promise<Bot | null | undefined>((resolve, reject) => {
        let remaining: number | null = null
        let started = false
        timeout = setTimeout(() => resolve(undefined), BOT_SNAPSHOT_TIMEOUT)
        close = client.events(0, 'desktop', (event) => {
          if (event.type === 'hello') {
            if (started || event.hostId !== hostId) return resolve(undefined)
            if (event.catchUp === 0) return resolve(null)
            started = true
            remaining = event.catchUp
            return
          }
          if (!started) return
          if (event.type === 'resync' || event.type === 'undecodable') return resolve(undefined)
          if (event.type === 'bot' && event.bot.id === botId) return resolve(event.bot)
          if (remaining === null && event.type === 'botDeleted' && event.id === botId) return resolve(undefined)
          if (remaining !== null && --remaining === 0) resolve(null)
        }, (error) => error ? reject(error) : resolve(undefined))
      })
    } finally {
      clearTimeout(timeout)
      close?.()
    }
  }

  private applyBotDeletion(id: string, rev: number, mode: 'event' | 'replay' | 'confirmed') {
    this.pendingBotDeletions.delete(id)
    this.deletedBotRevisions.set(id, rev)
    this.bots.delete(id)
    this.streamedCompletions.delete(id)
    this.publishedCompletions.delete(id)
    this.explicitReplayReplies.delete(id)
    this.completionHiddenThrough.delete(id)
    this.floors.delete(id)
    if (mode !== 'event') {
      this.discardCompletion(id)
      this.discardRoomFailures(id)
      this.streamedIslandBots.delete(id)
      this.discardDirectFailure(id)
      const local = this.entries.get(id)?.filter((e) => e.id.startsWith('local-'))
      if (local?.length) this.entries.set(id, local)
      else this.entries.delete(id)
      if (mode === 'confirmed') {
        this.sidePanels.removeBot(id)
        if (this.selection === id) this.selection = null
      }
    } else {
      this.clearDeletedBot(id)
    }
    this.onRosterChanged?.()
  }

  protected clearDeletedBot(id: string) {
    this.discardCompletion(id)
    this.discardRoomFailures(id)
    this.streamedIslandBots.delete(id)
    this.discardDirectFailure(id)
    this.forgetConversations(id)
    this.entries.delete(id)
    if (this.selection === id) this.selection = null
  }

  private resetMirror(hostId: string) {
    this.iconsRevision = -1
    this.applyIcons({})
    this.clearDrafts()
    this.clearSyncedChats()
    this.selection = null
    this.rev = 0
    this.hostId = hostId
    this.historyComplete = new Set()
    this.floors = new Map()
    this.screen = null
    this.refetched = null
    this.restoring = false
    this.olderThreads.forget()
    this.saveCache()
  }

  protected clearSyncedChats(_restoredThrough?: number) {
    this.mirrorEpoch++
    this.pendingBotDeletions.clear()
    this.clearCompletions()
    this.pendingRoomFailures.clear()
    this.pendingDirectFailures.clear()
    this.removedDirectFailures.clear()
    this.streamedIslandBots.clear()
    this.directFailures.clear()
    this.artifacts.reset()
    this.bots = new Map()
    this.threadTranscripts.clearHostEntries()
    this.entries = keptEntries(this.entries, (e) => e.id.startsWith('local-'))
    for (const [id, entries] of this.entries) {
      this.entries.set(id, entries.map((e) => e.data.status === 'sending'
        ? { ...e, data: { ...e.data, status: 'failed' } }
        : e))
    }
    this.onRosterChanged?.()
    this.changed()
  }

  /** Fetches everything again from rev 0, underneath what's shown: the chats keep their entries until the catch-up has all arrived (`finishRefetch`). */
  private refetchAll() {
    this.rev = 0
    // Refetching the same host drops pending notices, not the completions already seen.
    this.replayedCompletionBots.clear()
    this.explicitReplayReplies.clear()
    this.pendingCompletionReplies.clear()
    this.streamedIslandBots.clear()
    this.directFailures.clear()
    this.pendingDirectFailures.clear()
    this.removedDirectFailures.clear()
    this.replaySendReceipts.clear()
    this.deletedBotRevisions.clear()
    this.refetched = new Set()
    this.historyComplete = new Set()
    this.resetWorkflowMirror()
  }

  /** Reconnects have no live-workflow replay: refresh the summary plus the open detail and run. */
  private async reloadWorkflowMirror() {
    await this.loadWorkflowSummaries()
    const session = this.workflowSession
    if (!session) return
    if (!session.dirty) void this.pullWorkflowDetail(session.id)
    if (session.runId) void this.pullWorkflowRun(session.runId)
    else if (session.followLive) {
      const client = this.live
      if (!client) return
      try {
        const { runs } = await workflowRuns(client, session.id, 1)
        const open = runs.find((run) => run.status === 'running' || run.status === 'approval' || run.status === 'stopping')
        if (open) void this.pullWorkflowRun(open.id)
      } catch (error) {
        this.reportWorkflowFailure(error)
      }
    }
  }

  private async loadWorkflowSummaries() {
    const client = this.live
    if (!client || this.hello?.workflows !== true || this.workflowMethodMissing) return
    try {
      const { workflows } = await listWorkflows(client)
      if (this.retired || this.hello?.workflows !== true) return
      this.workflows = workflows
      this.changed()
    } catch (error) {
      this.reportWorkflowFailure(error)
    }
  }

  private ingestWorkflow(event: Extract<HostEvent, { type: 'workflow' }>) {
    if (event.change === 'deleted') {
      this.workflows = this.workflows.filter((item) => item.id !== event.workflowId)
      if (this.workflowSession?.id === event.workflowId) {
        this.workflowSession = null
        this.workflowDetail = null
        this.workflowRun = null
        this.workflowDeleted = 'This workflow was deleted'
      }
      return
    }
    if (event.change === 'enabled' && event.enabled !== undefined) {
      this.workflows = this.workflows.map((item) => item.id === event.workflowId ? { ...item, enabled: event.enabled! } : item)
    }
    void this.loadWorkflowSummaries()
    if (event.change === 'graph') {
      const session = this.workflowSession
      if (session && session.id === event.workflowId && !session.dirty) void this.pullWorkflowDetail(event.workflowId)
      return
    }
    const session = this.workflowSession
    // A run opened from history is not "live", but it still has to hear that it finished
    // or that its stop landed. Otherwise the canvas stays on the snapshot from when it was opened.
    if (session && session.id === event.workflowId && event.runId && (session.followLive || session.runId === event.runId)) {
      void this.pullWorkflowRun(event.runId)
    }
    if (session && session.id === event.workflowId && !event.runId && event.stepId) void this.pullWorkflowSoloStep(event.workflowId, event.stepId)
  }

  private async pullWorkflowSoloStep(workflowId: string, stepId: string) {
    const client = this.live
    if (!client || this.workflowStepMissing) return
    try {
      const { step } = await fetchWorkflowStep(client, stepId)
      if (this.retired || this.workflowSession?.id !== workflowId) return
      this.workflowSoloStep = step
      this.changed()
    } catch (error) {
      // Not reportWorkflowFailure's "unknown method": that would hide workflows a host from before `workflowStep` runs.
      if (error instanceof HostError && error.message === 'unknown method') this.workflowStepMissing = true
      else this.reportWorkflowFailure(error)
    }
  }

  private async pullWorkflowDetail(id: string) {
    const client = this.live
    if (!client) return
    try {
      const { workflow } = await fetchWorkflow(client, id, false)
      const session = this.workflowSession
      if (this.retired || !session || session.id !== id || session.dirty) return
      this.workflowDetail = workflow
      this.workflowDetailToken += 1
      this.changed()
    } catch (error) {
      this.reportWorkflowFailure(error)
    }
  }

  private async pullWorkflowRun(runId: string) {
    const client = this.live
    if (!client) return
    const token = ++this.workflowRunToken
    try {
      const { run } = await fetchWorkflowRun(client, runId)
      if (token !== this.workflowRunToken || this.retired) return
      const session = this.workflowSession
      if (!session) return
      const watching = session.followLive || session.runId === runId
      if (!watching) return
      if (session.followLive && session.runId && session.runId !== runId) return
      this.workflowRun = run
      if (session.runId !== runId) this.workflowSession = { ...session, runId }
      this.changed()
    } catch (error) {
      this.reportWorkflowFailure(error)
    }
  }

  /**
   * The catch-up from rev 0 brought only each chat's newest entries and never says one is gone, so the held
   * ones it didn't bring go: an older one kept would hide the gap from `loadOlder`, which pages from the
   * oldest one held. Messages still sending stay.
   */
  private finishRefetch() {
    const kept = this.refetched
    if (!kept) return
    if (this.restoring) {
      for (const id of this.deletedBotRevisions.keys()) {
        if (!this.bots.has(id)) this.clearDeletedBot(id)
      }
    }
    this.refetched = null
    this.restoring = false
    this.entries = keptEntries(this.entries, (e) => e.id.startsWith('local-') || kept.has(e.id))
  }

  private finishReplaySends() {
    for (const { entry, findLocal } of this.replaySendReceipts.values()) {
      if (this.bots.has(entry.botId) || !this.deletedBotRevisions.has(entry.botId)) {
        this.upsert(entry, findLocal(entry))
      }
    }
    this.replaySendReceipts.clear()
  }

  private isBelowFloor(e: Entry) {
    const held = !!this.entries.get(e.botId)?.some((x) => x.id === e.id)
    return isOutsideLoadedWindow(this.floors.get(e.botId), held, e)
  }

  protected bump(r: number) {
    this.rev = Math.max(this.rev, r)
  }

  // MARK: link

  protected get live(): HostClient | null {
    return this.connection.kind === 'online' && !this.heldDrop && !this.retired && !this.paused ? this.client : null
  }

  /** The client once the link is up. A reconnect in progress is waited out (headers show it). */
  async ready(deadline = Date.now() + ACTION_PATIENCE): Promise<HostClient> {
    let counted = false
    let retried = false
    this.resume()
    try {
      while (!this.retired) {
        if (this.live) return this.live
        switch (this.connection.kind) {
          case 'online':
          case 'connecting':
            break
          case 'offline':
            if (!retried) {
              retried = true
              this.restartStream()
              break
            }
            throw HostError.unreachable()
          case 'unpaired':
            throw HostError.unreachable()
          case 'computerOffline':
            // On its way: waited for, as a reconnect is.
            if (this.isWaking) break
            // A cloud computer asleep wakes when this device connects: reconnect once and wait for it.
            if (this.cloudHosting && !retried) {
              retried = true
              this.restartStream()
              break
            }
            throw new HostError(0, trNow('Your computer is offline.'))
          case 'unauthorized':
            throw new HostError(401, this.connection.message)
        }
        if (Date.now() >= deadline) break
        if (!counted) {
          counted = true
          this.waiting++
          this.changed()
        }
        await sleep(100)
      }
      throw this.isWaking ? new HostError(0, trNow('Still waking the computer: try again in a moment.')) : HostError.unreachable()
    } finally {
      if (counted) {
        this.waiting--
        this.changed()
      }
    }
  }

  /** Runs `op` once the link is up; with `replay`, a call the link dropped under is tried again. */
  protected async withLink<T>(op: (c: HostClient) => Promise<T>, replay = false): Promise<T> {
    const deadline = Date.now() + ACTION_PATIENCE
    for (;;) {
      const client = await this.ready(deadline)
      try {
        return await op(client)
      } catch (error) {
        if (replay && error instanceof HostError && error.isTransient && Date.now() < deadline) {
          await sleep(500)
          continue
        }
        throw error
      }
    }
  }

  /** Fire and forget (resolving to whether it went through): what waiting and retrying couldn't settle reaches the dialog, after `undo` takes back what the action already showed. */
  protected perform(op: (c: HostClient) => Promise<unknown>, replay = false, undo?: () => void): Promise<boolean> {
    return undoOnFailure(this.withLink(op, replay), undo, (message) => {
      this.lastError = message
      this.changed()
    })
  }

  /** Views register while visible, a chat by its bot's id and a thread by its thread's. Multiple windows may read the
   * same conversation. */
  setReading(token: string, botId: string, active: boolean) {
    if (active) {
      this.readingViews.set(token, botId)
      if (this.connection.kind === 'online') this.markRead(botId)
    } else {
      this.readingViews.delete(token)
    }
  }

  /** A chat of `botId`'s (or the thread `botId`) is on screen in a focused window. */
  private isReading(botId: string) {
    return [...this.readingViews.values()].includes(botId)
  }

  private acknowledgeVisible(botId: string, entry?: Entry) {
    if (this.connection.kind !== 'online') return
    if (!this.isReading(botId) || (entry && !isChat(entry))) return
    this.markRead(botId)
  }

  markRead(botId: string) {
    this.seeThread(botId)
    void (async () => {
      if (!this.live) await sleep(INITIAL_GRACE)
      const client = this.live
      if (!client) return
      try {
        await client.call('markRead', { botId })
      // eslint-disable-next-line no-restricted-syntax -- the visible scope is acknowledged again when the link recovers
      } catch {}
    })()
  }

  /** The thread `thread` was seen: its row's white or coral dot goes before the host says so (amber stays until
   * answered). Nothing for a chat's id. */
  private seeThread(thread: string) {
    for (const bot of this.bots.values()) {
      if (!bot.work.some((t) => t.thread === thread && clearsOnOpen(t.dot))) continue
      const work = bot.work.map((t) => (t.thread === thread && clearsOnOpen(t.dot) ? { ...t, dot: null } : t))
      this.bots.set(bot.id, { ...bot, work })
      this.changed()
    }
  }

}
