import {
  isGroup,
  isWorking,
  needsYou,
  normalizeBot,
  unseen,
  type Bot,
  type BotDraft,
  type DirListing,
  type Entry,
  type GroupDraft,
  type Hello,
  type LoginProfile,
  type ModelPick,
  type ReplyQuote,
  type SandboxChange,
  normalizeScreen,
  sandboxWhileSaving,
  type ScreenState,
  type SharedFile,
  type Usage,
} from '@shared/models'
import { normalizePullRequest, type PullRequest } from '@shared/pull-request'
import type { CallLine } from '@shared/calls'
import { isTold, localEntryId, unsentEntries } from '@shared/threads'
import { OLD_MAX_THREADS, pendingCards, type ThreadModel, type ThreadOptions, type ThreadSetup } from '@shared/work'
import { normalizePlanText, type PlanText } from '@shared/plans'
import type { Login } from '@shared/fallbacks'
import { HostError, type HostClient, type ThreadUploadTarget } from '../client/host-client'
import { readSharedFile } from '../../shared/files.ts'
import { errorText } from '../lib/error-text'
import { latestOnly } from '../lib/latest-only'
import { trNow } from '../lib/tr-now.ts'
import { prefs } from '../lib/prefs'
import { noteActiveDay } from '../lib/use-kofi-ask'
import { analytics } from './analytics'
import { updatePayload } from './bot-draft'
import { BotExport } from './bot-import'
import { FileDownloads, type DownloadOutcome } from './file-downloads'
import { BotSections } from './bot-sections'
import { DevServerCommands } from './dev-servers'
import { RemoteComputerCalls } from './bot-computers'
import { BotSync, sleep, type EventStream } from './bot-sync'
import { fileSize, filesToResend, type OutgoingFile } from './outgoing-files.ts'
import { canRecall, canRecallStopped, refusalText, stopNotice, type RecallAnswer } from '@shared/recall'
import { refilled } from '@shared/rewind'
import type { RecalledThreadEntry } from '@shared/composer-drafts'
import { originalDelivery, recalledMessage } from './thread-edit-draft'
import type { DraftFiles, SavedThreadEdit } from './draft-files'

export { builtInBackendName, type Connection } from './bot-mirror'

/** What a message carries besides its text; `replyTo` shows on the bubble until the computer's own quote replaces it. */
export interface SendOptions {
  files?: OutgoingFile[]
  nonce?: string
  pasted?: string[]
  replyTo?: ReplyQuote | null
  /** The voice call it was said in. */
  call?: string | null
}

/** What became of the bot's folder in a rewind (`rewind`'s `folder`). */
export type RewindFolder = 'kept' | 'restored' | 'unavailable' | 'failed'

/** A thread, as the computer is asked about it: the bot and its task, never the thread's own id. */
export interface ThreadRef {
  botId: string
  taskId: string
}

export const threadDraftKey = ({ botId, taskId }: ThreadRef) => `${botId}/thread/${taskId}`

export const QUICK_REACTIONS = ['👍', '❤️', '😂', '🎉', '👀', '✅']

/** How many older pages opening a task's card loads to find it, like the iPhone. */
const CARD_PAGES = 5
const CARD_REPLAY_TIMEOUT = 20_000
const HISTORY_PAGE_SIZE = 100

const oldestLoadedSeq = (chat: Entry[]) => chat.find((e) => e.seq > 0 && e.seq !== Number.MAX_SAFE_INTEGER)?.seq

interface PagedSend {
  readonly stream: Readonly<EventStream>
  readonly entryId: string
  readonly seq: number
}

interface PendingSend {
  readonly botId: string
  readonly generation: symbol
  receipt?: { entry: Entry; hostId: string }
  checkedOn?: Readonly<EventStream>
  paged?: PagedSend
}

interface UnstreamedSend {
  readonly rev: number
  readonly local: Entry
  readonly files?: OutgoingFile[]
  readonly thread?: { ownerBotId: string; entryId: string; seq: number; recalls?: readonly RecalledThreadEntry[] }
  reportedAfterCursor?: true
}

interface ThreadSendReceipt {
  botId: string
  local: Entry
  entry: Entry
  hostId: string
  checkedOn?: Readonly<EventStream>
}

interface ThreadSendRejection {
  entry: Entry
  stream: Readonly<EventStream>
}

interface ThreadDraftLink {
  stream: Readonly<EventStream>
  epoch: number
  computerId: string
}

interface ThreadRecallReceipt {
  origin: RecalledThreadEntry
  answer: RecallAnswer
  via: 'button' | 'key'
  link: ThreadDraftLink
}

interface ThreadUnqueue {
  origin: RecalledThreadEntry
  issuedOn: Readonly<EventStream>
  requestDone: boolean
  read?: { stream: Readonly<EventStream>; pending: boolean }
  hiddenRow?: Entry
}

interface ThreadEditWrite {
  link: ThreadDraftLink
  recalls: readonly RecalledThreadEntry[]
}

interface PreparedThreadSend extends ThreadEditWrite {
  attachments?: string[]
}

function sameDraftLink(a: ThreadDraftLink | undefined, b: ThreadDraftLink) {
  return a?.stream === b.stream && a.epoch === b.epoch && a.computerId === b.computerId
}

function matchesRecallHost(origin: RecalledThreadEntry, link: ThreadDraftLink) {
  return origin.computerId === link.computerId && origin.hostId === link.stream.hostId
}

const DRAFT_UNCONFIRMED = "Couldn't confirm the original message. Your draft was kept."
const DRAFT_ALREADY_SENT = 'The original message was already sent. Your draft was kept.'
const UPDATE_HOST = 'Update Codync on that computer.'

function unknownMethod(error: unknown) {
  return error instanceof HostError && error.status === 404 && error.message === 'unknown method'
}

function matchesThreadSend(entry: Entry, threadId: string, nonce: string) {
  return entry.kind === 'user' && entry.botId === threadId && !!entry.id && entry.id !== localEntryId(nonce) &&
    Number.isSafeInteger(entry.seq) && entry.seq > 0 && entry.data?.clientNonce === nonce
}

function isQueuedUnqueueRow(row: Entry): boolean {
  return row.kind === 'user' && row.data.status === 'queued' && !row.data.removed && !isTold(row)
}

function acceptsThreadEdit(entry: Entry) {
  if (!entry.data) return false
  const status = entry.data.status
  return !entry.data.removed && (status == null || status === 'queued' || status === 'sent' || status === 'completed')
}

function matchesSavedThreadEdit(entry: Entry, edit: SavedThreadEdit, slot: string) {
  const nonce = entry.data?.clientNonce
  if (!nonce || isTold(entry) || !matchesThreadSend(entry, edit.recalls[0]!.threadId, nonce)) return false
  if (nonce === edit.nonce) return true
  const prior = edit.prior?.find((row) => row.nonce === nonce)
  return acceptsThreadEdit(entry) && (prior ? prior.entryId === entry.id && prior.seq === entry.seq : nonce === slot)
}

/**
 * One computer's mirror (bots, transcripts), kept by one events stream (catch-up since
 * `rev`, then live). Port of kit's `BotStore`.
 */
export class BotStore extends BotSync {
  readonly fileDownloads = new FileDownloads(() => this.changed())
  readonly sections = new BotSections(() => this.bots, () => this.changed(), (op, undo) => this.performWithMirrorUndo(op, undo))
  readonly devServers = new DevServerCommands((op) => this.perform(op), (op) => this.withLink(op))
  /** A bot's other computers (`botComputers` and the calls that change them). */
  readonly remoteComputers = new RemoteComputerCalls((op) => this.withLink(op))
  readonly botExport = new BotExport(this)

  override retire() {
    this.pendingSends.clear()
    this.threadSendReceipts.clear()
    this.threadSendRejections.clear()
    this.threadEditSends.clear()
    this.threadEditSlots.clear()
    this.threadRecallReceipts.clear()
    this.threadUnqueues.clear()
    this.unstreamedSends.clear()
    this.outgoingFiles.clear()
    this.fileDownloads.retire()
    super.retire()
  }

  private outgoingFiles = new Map<string, OutgoingFile[]>()
  private readonly pendingSends = new Map<string, PendingSend>()
  private readonly threadSendReceipts = new Map<string, ThreadSendReceipt>()
  private readonly threadSendRejections = new Map<string, ThreadSendRejection>()
  private readonly threadUnqueues = new Map<string, ThreadUnqueue>()
  private readonly unstreamedSends = new Map<string, UnstreamedSend>()
  // A removal only proves the current stream; no confirmation is saved on disk.
  private readonly threadDraftProofs = new WeakMap<RecalledThreadEntry, ThreadDraftLink>()
  private readonly threadRecallReceipts = new Set<ThreadRecallReceipt>()
  private archivedDraftLink?: ThreadDraftLink
  private readonly threadDraftBusy = new Set<string>()
  private readonly threadDraftStatuses = new Map<string, string>()
  private readonly threadEditSends = new Map<string, readonly RecalledThreadEntry[]>()
  private readonly threadEditSlots = new Map<string, string>()
  private readonly parkedRecallRows = new WeakMap<SavedThreadEdit, Entry>()
  private restoredEditShelf?: DraftFiles

  private checkMirror(epoch: number) {
    if (epoch !== this.mirrorEpoch || this.retired) throw new Error(trNow('Try again'))
  }

  private performWithMirrorUndo(op: (client: HostClient) => Promise<unknown>, undo: () => void) {
    const epoch = this.mirrorEpoch
    return this.perform(async (client) => {
      if (epoch !== this.mirrorEpoch) return
      try {
        await op(client)
      } catch (error) {
        if (epoch === this.mirrorEpoch) throw error
      }
    }, true, () => {
      if (epoch === this.mirrorEpoch) undo()
    })
  }

  protected override upsert(entry: Entry, pending?: Entry) {
    super.upsert(entry, pending)
    if (!pending?.data.clientNonce) return
    this.forgetPendingSend(pending.data.clientNonce)
    this.recordSendConfirmation(pending)
  }

  protected override pendingSendFor(entry: Entry) {
    if (entry.data.removed) return
    const local = super.pendingSendFor(entry)
    if (!local) return
    const held = this.entries.get(entry.botId)?.find(({ id }) => id === entry.id)
    return held?.data.removed && held.rev >= entry.rev ? undefined : local
  }

  private recordSendConfirmation(pending: Entry) {
    noteActiveDay()
    if (!pending.data.call) prefs.promptsSent.set(prefs.promptsSent.get() + 1)
  }

  protected override deferReplayedSend(entry: Entry, local: Entry, hostId: string) {
    const nonce = entry.data.clientNonce
    if (!nonce) return () => undefined
    const pending = this.trackPendingSend(nonce, local.botId)
    if (!pending) return () => undefined
    // A later stream can use this receipt to locate the row in history.
    pending.receipt = { entry, hostId }
    return (replayed: Entry) => {
      if (this.pendingSends.get(nonce) !== pending || replayed.botId !== pending.botId || replayed.data.clientNonce !== nonce) return
      return this.pendingSendFor(replayed)
    }
  }

  protected override latestHostRevision(): number {
    let latest = super.latestHostRevision()
    for (const { rev } of this.unstreamedSends.values()) latest = Math.max(latest, rev)
    for (const { entry } of this.threadSendRejections.values()) latest = Math.max(latest, entry.rev)
    return latest
  }

  protected override bump(rev: number) {
    super.bump(rev)
    if (this.currentEventStream?.caughtUp) this.releaseStreamedChatSends()
  }

  private releaseStreamedChatSends() {
    for (const [nonce, held] of this.unstreamedSends) {
      if (held.rev <= this.rev) {
        if (held.thread) this.trackThreadSendRetained(held)
        else this.unstreamedSends.delete(nonce)
      }
    }
  }

  private trackThreadSendRetained(held: UnstreamedSend) {
    if (held.reportedAfterCursor) return
    held.reportedAfterCursor = true
    analytics.track({ event: 'thread_send_retained_after_cursor' })
  }

  protected override applyThreadEntry(threadId: string, entry: Entry) {
    this.applyThreadEntryAndSend(threadId, entry)
    const removal = this.threadUnqueues.get(entry.id)
    if (removal?.origin.threadId === threadId) this.clearSettledThreadUnqueue(removal, this.threadUnqueueRow(removal.origin))
  }

  private applyThreadEntryAndSend(threadId: string, entry: Entry) {
    const nonce = entry.data.clientNonce
    if (!nonce || !matchesThreadSend(entry, threadId, nonce)) {
      super.applyThreadEntry(threadId, entry)
      return
    }
    const stream = this.currentEventStream
    if (stream && this.reconcileSavedThreadEdit(entry, stream, { live: true })) return
    if (this.threadEditSlots.has(nonce)) return
    if (stream && !this.matchesEditReceiptScope(nonce, stream)) return
    const backup = this.unstreamedSends.get(nonce)
    const held = backup?.local.botId === threadId && backup.thread?.entryId === entry.id && backup.thread.seq === entry.seq
      ? backup : undefined
    if (held && (entry.rev < held.rev || (entry.data.removed && entry.rev === held.rev))) return
    const recalled = typeof entry.data.recalled === 'number'
    if ((held && entry.data.removed && !recalled && !stream?.caughtUp) || this.threadRowSuperseded(entry)) return
    const local = this.threadEntriesOf(threadId).find((e) => e.id === localEntryId(nonce) && !e.data.removed)
    super.applyThreadEntry(threadId, entry)
    if (held) this.unstreamedSends.delete(nonce)
    if (entry.data.removed && stream) {
      const failed = local ?? held?.local
      if (!failed) return
      if (recalled) {
        if (local) this.discardFromThread(local)
        else this.forgetThreadSend(nonce)
        return
      }
      if (!local && held) {
        if (held.files) this.outgoingFiles.set(nonce, held.files)
        if (held.thread?.recalls) this.threadEditSends.set(nonce, held.thread.recalls)
        analytics.track({ event: 'thread_send_reply_superseded_by_removal' })
      }
      this.threadSendRejections.set(nonce, { entry, stream })
      this.threadSendReceipts.delete(nonce)
      this.markThreadSendFailed(failed)
    } else if (local) {
      noteActiveDay()
      this.forgetThreadSend(nonce)
    }
  }

  private keepUnstreamedSend(entry: Entry, local: Entry, stream: Readonly<EventStream>, ownerBotId?: string) {
    const nonce = local.data.clientNonce
    const cursorPassedSend = stream.caughtUp && entry.rev <= this.rev
    // Catch-up skips thread entries, so the cursor cannot confirm them.
    if (!nonce || (ownerBotId === undefined && cursorPassedSend)) return
    const thread = ownerBotId === undefined ? undefined : {
      ownerBotId, entryId: entry.id, seq: entry.seq, recalls: this.threadEditSends.get(nonce),
    }
    const held = {
      rev: entry.rev, local, files: this.outgoingFiles.get(nonce), thread,
      reportedAfterCursor: this.unstreamedSends.get(nonce)?.reportedAfterCursor,
    }
    this.unstreamedSends.set(nonce, held)
    if (thread && cursorPassedSend) this.trackThreadSendRetained(held)
  }

  protected override afterEventCatchUp() {
    this.releaseStreamedChatSends()
    const stream = this.currentEventStream
    for (const [nonce, pending] of this.pendingSends) {
      const { paged } = pending
      pending.paged = undefined
      if (paged && paged.stream === stream && this.confirmPagedSend(nonce, pending.botId, paged)) continue
      void this.settleSendReceipt(nonce, pending)
    }
    for (const [nonce, pending] of this.threadSendReceipts) void this.settleThreadSend(nonce, pending)
    this.checkThreadUnqueues()
    this.offerThreadRecalls()
    const shelf = this.draftFiles
    void shelf.ready.then(() => this.restoreThreadEdits(shelf))
  }

  protected override afterBotEvent() {
    this.offerThreadRecalls()
    this.checkThreadUnqueues()
  }

  protected override clearDrafts() {
    this.threadRecallReceipts.clear()
    this.discardThreadEdits()
    super.clearDrafts()
  }

  private discardThreadEdits(botId?: string) {
    for (const [nonce, recalls] of this.threadEditSends) {
      const origin = recalls[0]!
      if (botId !== undefined && origin.botId !== botId) continue
      const local = this.threadEntriesOf(origin.threadId).find(({ id }) => id === localEntryId(nonce))
      this.unstreamedSends.delete(nonce)
      if (local) this.discardFromThread(local)
      else this.forgetThreadSend(nonce)
    }
  }

  protected override clearSyncedChats(restoredThrough?: number) {
    if (restoredThrough !== undefined) {
      for (const [nonce, { rev, local, files, thread }] of this.unstreamedSends) {
        if (rev <= restoredThrough && !this.threadEditSlots.has(nonce)) continue
        if (files) this.outgoingFiles.set(nonce, files)
        if (thread) {
          if (thread.recalls) this.threadEditSends.set(nonce, thread.recalls)
          this.threadTranscripts.keepLocal(local)
        }
        else super.upsert(local)
      }
    }
    this.unstreamedSends.clear()
    this.pendingSends.clear()
    this.threadSendReceipts.clear()
    this.threadSendRejections.clear()
    this.threadUnqueues.clear()
    super.clearSyncedChats()
  }

  protected override clearDeletedBot(id: string) {
    for (const [entryId, { origin }] of this.threadUnqueues) {
      if (origin.botId === id) this.threadUnqueues.delete(entryId)
    }
    for (const [nonce, { local, thread }] of this.unstreamedSends) {
      if ((thread?.ownerBotId ?? local.botId) === id) this.unstreamedSends.delete(nonce)
    }
    for (const entry of this.entries.get(id) ?? []) {
      if (entry.id.startsWith('local-') && entry.data.clientNonce) this.forgetPendingSend(entry.data.clientNonce)
    }
    this.discardThreadEdits(id)
    super.clearDeletedBot(id)
  }

  private trackPendingSend(nonce: string, botId: string) {
    const pending = this.pendingSends.get(nonce) ?? { botId, generation: Symbol() }
    if (pending.botId !== botId) return
    this.pendingSends.set(nonce, pending)
    return pending
  }

  private forgetPendingSend(nonce: string) {
    this.pendingSends.delete(nonce)
    this.outgoingFiles.delete(nonce)
  }

  private confirmSend(entry: Entry | undefined, local: Entry) {
    if (entry) this.upsert(entry, local)
    else {
      this.dropEntry(local)
      this.recordSendConfirmation(local)
    }
    this.changed()
    this.scheduleSave()
  }

  private confirmSendReceipt(entry: Entry, local: Entry) {
    const first = oldestLoadedSeq(this.allEntries(entry.botId))
    // A receipt below the loaded window must leave the history cursor where it is.
    this.confirmSend(first === undefined || entry.seq >= first ? entry : undefined, local)
  }

  private confirmPagedSend(nonce: string, botId: string, { stream, entryId, seq }: PagedSend) {
    const saved = this.entries.get(botId)?.find((e) => e.id === entryId && e.seq === seq && e.data.clientNonce === nonce)
    if (!saved) return false
    const local = this.pendingSendFor(saved)
    if (!local) return false
    this.keepUnstreamedSend(saved, local, stream)
    this.confirmSend(undefined, local)
    return true
  }

  private async settleSendReceipt(nonce: string, pending: PendingSend) {
    const stream = this.currentEventStream
    const { receipt } = pending
    if (!receipt || !stream?.caughtUp || pending.checkedOn === stream) return
    const { entry, hostId } = receipt
    if (!super.pendingSendFor(entry)) return

    pending.checkedOn = stream
    const beforeSeq = entry.seq + 1
    const canRead = hostId && stream.hostId === hostId && entry.rev <= stream.rev &&
      Number.isSafeInteger(entry.seq) && Number.isSafeInteger(beforeSeq)
    const saved = canRead ? (await stream.client.history(entry.botId, beforeSeq, 1).catch(() => undefined))?.[0] : undefined
    if (this.currentEventStream !== stream || this.pendingSends.get(nonce) !== pending) return

    if (saved?.kind === 'user' && saved.id === entry.id && saved.botId === entry.botId &&
        saved.seq === entry.seq && saved.data?.clientNonce === nonce) {
      const local = this.pendingSendFor(saved)
      if (local) {
        this.confirmSendReceipt(saved, local)
        return
      }
    }
    this.markSendFailed(nonce, pending)
  }

  /** The message sent from here last: its row in the queue scrolls into view (`QueuedMessages`). */
  lastSentNonce: string | null = null

  /** A new MCP app's command, with the token shown only once: kept here, so leaving Computers while it's made never loses it. */
  mcpCommand: string | null = null

  setMcpCommand(command: string | null) {
    this.mcpCommand = command
    this.changed()
  }

  send(text: string, botId: string, { files = [], nonce = crypto.randomUUID(), pasted = [], replyTo = null, call = null }: SendOptions = {}) {
    const trimmed = text.trim()
    if ((!trimmed && !files.length) || this.retired) return
    const epoch = this.mirrorEpoch
    const pending: PendingSend = { botId, generation: Symbol() }
    this.pendingSends.set(nonce, pending)
    let uploadStream: Readonly<EventStream> | undefined
    const activeStream = (client: HostClient) => {
      this.checkMirror(epoch)
      if (this.pendingSends.get(nonce) !== pending) throw new Error(trNow('Try again'))
      const stream = this.currentEventStream
      if (uploadStream && stream !== uploadStream) throw new Error(trNow('Try again'))
      if (stream?.client !== client) throw HostError.unreachable()
      return stream
    }
    this.lastSentNonce = nonce
    const data: Entry['data'] = { text: trimmed, status: 'sending', clientNonce: nonce }
    if (call) data.call = call
    if (replyTo) data.replyTo = replyTo
    if (files.length) {
      data.attachments = files.map((f) => ({ id: f.id, name: f.name, size: fileSize(f) }))
      this.outgoingFiles.set(nonce, files)
    }
    this.upsert({
      id: `local-${nonce}`, seq: Number.MAX_SAFE_INTEGER, botId, rev: 0, kind: 'user',
      turn: 0, data, createdAt: Date.now(), updatedAt: 0,
    })
    this.changed()
    void (async () => {
      try {
        // A nonce deduplicates the send. Its uploads can only repeat on their original stream.
        const { entry, stream } = await this.withLink(async (client) => {
          const stream = activeStream(client)
          if (files.length) uploadStream ??= stream
          const checkActive = () => activeStream(client)
          try {
            const ids = files.length ? await uploadFiles(client, botId, files, undefined, checkActive) : null
            checkActive()
            const entry = await client.send(botId, trimmed, nonce, ids, pasted, replyTo, call)
            return { entry, stream }
          } catch (error) {
            if (uploadStream && error instanceof HostError && error.isTransient) checkActive()
            throw error
          }
        }, true)
        if (this.pendingSends.get(nonce) !== pending) return
        const local = this.pendingSendFor(entry)
        if (!local || entry.botId !== botId || entry.data.clientNonce !== nonce) throw new Error(trNow('Try again'))
        if (stream === this.currentEventStream) {
          this.keepUnstreamedSend(entry, local, stream)
          this.confirmSendReceipt(entry, local)
        } else {
          pending.receipt ??= { entry, hostId: stream.hostId }
          void this.settleSendReceipt(nonce, pending)
        }
      } catch (error) {
        if (this.pendingSends.get(nonce) !== pending || pending.receipt) return
        if (this.outgoingFiles.has(nonce)) this.lastError = `Couldn't send the files: ${error instanceof Error ? error.message : error}`
        this.markSendFailed(nonce, pending)
      }
    })()
  }

  /** Asks this computer to update itself while it's behind this app (`installHostUpdate`). */
  requestHostUpdate() {
    this.hostUpdate = { kind: 'requested', at: Date.now() }
    this.changed()
    void this.withLink((c) => c.call('installHostUpdate', {})).catch((error: unknown) => {
      this.hostUpdate = { kind: 'failed', message: error instanceof Error ? error.message : String(error) }
      this.changed()
    })
  }

  retry(entry: Entry) {
    const files = filesToResend(entry, this.outgoingFiles)
    if (!files) return this.setError(trNow("This message's files aren't on this device anymore. Delete it and attach them again."))
    const text = entry.data.text ?? ''
    if (!text && !files.length) return
    this.dropEntry(entry)
    this.send(text, entry.botId, { files, nonce: entry.data.clientNonce, replyTo: entry.data.replyTo })
  }

  discard(entry: Entry) {
    this.dropEntry(entry)
    this.changed()
    this.scheduleSave()
  }

  private dropEntry(entry: Entry) {
    if (entry.data.clientNonce) this.forgetPendingSend(entry.data.clientNonce)
    this.entries.set(entry.botId, (this.entries.get(entry.botId) ?? []).filter((e) => e.id !== entry.id))
  }

  private markSendFailed(nonce: string, { botId, generation, paged }: PendingSend) {
    const list = this.entries.get(botId)
    const i = list?.findIndex((e) => e.id === localEntryId(nonce)) ?? -1
    if (!list || i < 0) {
      this.pendingSends.delete(nonce)
      return
    }
    // Expire the RPC receipt but keep the generation for history already being read.
    this.pendingSends.set(nonce, { botId, generation, paged })
    const next = [...list]
    const entry = next[i]!
    next[i] = { ...entry, data: { ...entry.data, status: 'failed' } }
    this.entries.set(botId, next)
    this.changed()
    this.scheduleSave()
  }

  /** A sent file's bytes: cached after the first fetch (sent files never change). */
  attachmentData(fileId: string, botId: string): Promise<Uint8Array | null> {
    return this.cachedFile(fileId, (client) => client.readUpload(botId, fileId))
  }

  /** A file a bot shared, read whole and checked: cached after the first fetch (shared files never change). */
  sharedFileData(file: SharedFile, entryId: string): Promise<Uint8Array | null> {
    return this.cachedFile(file.id, (client) => readSharedFile(file, (offset) => client.readFile(entryId, file.id, offset)))
  }

  private async cachedFile(id: string, fetch: (client: HostClient) => Promise<Uint8Array>): Promise<Uint8Array | null> {
    const cached = attachmentCache.get(id)
    if (cached) return cached
    const client = this.live
    if (!client) return null
    try {
      const data = await fetch(client)
      cacheAttachment(id, data)
      return data
    } catch {
      return null
    }
  }

  /** `doubleEsc`: the user pressed Esc twice in the chat (`useDoubleEsc`), which analytics tells from a press on Stop. */
  stop(botId: string, via?: 'doubleEsc') {
    void this.perform((c) => c.call('stop', via ? { botId, via } : { botId }), true)
  }

  /** Back to the head of the chain from a fallback: the bot's own agent, or with `taskId` that thread's; now if it's
   *  idle, else from its next turn. The host posts the chat line. */
  switchBack(botId: string, taskId?: string) {
    void this.perform((c) => c.call('switchBack', taskId ? { botId, taskId } : { botId }), true)
  }

  /** What a bot's chat runs on, picked in its message box (`setChatModel`): it becomes the bot's own, the agent it ran
   *  on moves to the front of its fallbacks, and an idle bot moves to it now. */
  setChatModel(botId: string, login: Login, model: ModelPick): Promise<boolean> {
    return this.perform((c) => c.call('setChatModel', { botId, backend: login.backend, loginProfile: login.loginProfile ?? null, model }))
  }

  /** A turn waiting for a limit to reset stays as it is: its messages don't go out again. */
  cancelResend(botId: string, taskId?: string) {
    void this.perform((c) => c.call('cancelResend', taskId ? { botId, taskId } : { botId }))
  }

  /** What rewinding to `entry` offers (`rewindPoint`): whether the bot's folder can go back too. One in a `thread` is
   *  named by its bot and task. */
  async rewindPoint(entry: Entry, thread?: ThreadRef): Promise<{ folder: boolean }> {
    const client = await this.ready()
    return client.call<{ folder: boolean }>('rewindPoint', { botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id })
  }

  /** Takes the chat back to the user's `entry` (`rewind`): the computer's updates take it and what followed it out of
   *  every client, and its text goes back to the message box (`draftKey`). With `folder`, the bot's folder goes back
   *  too; when it couldn't, the dialog says so. */
  rewind(entry: Entry, { folder, thread, draftKey }: { folder: boolean; thread?: ThreadRef; draftKey: string }): Promise<boolean> {
    if (thread && this.threadDraftRestorePending(draftKey)) return Promise.resolve(false)
    return this.perform(async (c) => {
      const res = await c.call<{ text: string; folder: RewindFolder }>('rewind', { botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id, folder })
      this.composerDrafts.set(draftKey, refilled(res.text, this.composerDrafts.get(draftKey)))
      if (res.folder === 'unavailable') this.lastError = "The chat was rewound. The bot's folder has no saved version from then, so it stayed as it is."
      else if (res.folder === 'failed') this.lastError = "The chat was rewound, but the bot's folder couldn't go back."
      this.changed()
    })
  }

  /** The bot's agent starts over (`via`: the bot's menu, or `/new` typed in its chat); the chat gets its divider. */
  newSession(botId: string, via: 'menu' | 'command' = 'menu') {
    void this.perform((c) => c.call('newSession', { botId, via }))
  }

  /** A finished call's line, with the rest of its transcript; the chat then shows the call's messages behind it. */
  async endCall(botId: string, call: string, seconds: number, lines: CallLine[]) {
    const epoch = this.mirrorEpoch
    try {
      // Safe to repeat: the computer ends a call once.
      const { entry } = await this.withLink((c) => {
        this.checkMirror(epoch)
        return c.call<{ entry: Entry | null }>('endCall', { botId, callId: call, seconds, lines })
      }, true)
      this.checkMirror(epoch)
      if (entry) this.upsert(entry)
    } catch (error) {
      if (epoch !== this.mirrorEpoch || this.retired) return
      this.lastError = error instanceof Error ? error.message : String(error)
    }
  }

  /** A call's audio is live: the lead speaks first (only a host with leads marks one, so an older host never gets this). */
  callStarted(botId: string, call: string) {
    if (!this.bots.get(botId)?.lead) return
    // Its opening is the call's, like everything said on it.
    void this.perform((c) => c.call('callStarted', { botId, callId: call }))
  }

  screenTakeover(on: boolean) {
    void this.perform(async (c) => {
      this.screen = normalizeScreen(await c.call<ScreenState>('screenTakeover', { on }))
      this.changed()
    }, true)
  }

  /** Only the computer itself may turn remote screen on. */
  async setScreenEnabled(on: boolean) {
    this.screen = normalizeScreen(await (await this.ready()).call<ScreenState>('setScreenEnabled', { enabled: on }))
    this.changed()
  }

  /** Product analytics on this computer; undefined before hello. */
  get analytics() {
    return this.hello?.analytics
  }

  /** Only the computer itself may change analytics (the host accepts it from loopback). */
  async setAnalytics(enabled: boolean) {
    const res = await (await this.ready()).call<{ enabled: boolean }>('setAnalytics', { enabled })
    if (this.hello) this.hello = { ...this.hello, analytics: res.enabled }
    this.changed()
  }

  /** Whether this computer starts a thread the user asks for themselves; false before hello or on older hosts. */
  get startsThreads() {
    return this.hello?.startThread === true
  }

  /** Threads may start without a bot here (`startThread` without `botId`). */
  get startsThreadsWithoutBot() {
    return this.hello?.threadsWithoutBot === true
  }

  /** A workflow can be built by talking to a thread here (`startThread` with `setup.workflow`). */
  get buildsWorkflowsInThreads() {
    return this.hello?.workflowThreads === true
  }

  /** A thread can be started on a login of its agent here (`startThread` with `setup.loginProfile`). */
  get startsThreadsOnLogins() {
    return this.hello?.threadLogins === true
  }

  /** A thread can start with files here (`startThread` with `attachments`). */
  get startsThreadsWithFiles() {
    return this.hello?.threadFiles === true
  }

  /** Bots have a list of projects and a worktree mode here; their `cwd` is always their own folder. */
  get hasProjects() {
    return this.hello?.projects === true
  }

  /** A new thread can name its place in a git project here (`startThread` with `setup.place`). */
  get startsThreadsInPlace() {
    return this.hello?.threadPlace === true
  }

  /** Plan threads here: `/plan`, the + menu's Plan, `readPlan`. */
  get hasPlanThreads() {
    return this.hello?.planThreads === true
  }

  /** The host filters notifications by level, and a bot can set its own. */
  get notificationLevels() {
    return this.hello?.notificationLevels === true
  }

  /** A bot's threads at once may be Unlimited here (`maxThreads` null). */
  get unlimitedThreads() {
    return this.hello?.unlimitedThreads === true
  }

  /** The most a bot's threads at once may be set to here. */
  get maxThreadsLimit() {
    return this.hello?.maxThreadsLimit ?? OLD_MAX_THREADS
  }

  /** Bots have shared folders here, linked into each new worktree of a project. */
  get fillsWorktrees() {
    return this.hello?.worktreeFill === true
  }

  /** A thread without a bot sent no folder gets one of its own here (an older host: the home folder). */
  get givesThreadsOwnFolders() {
    return this.hello?.threadFolders === true
  }

  /** An existing thread's model can be switched here (`setThreadModel`; its work row names it). */
  get switchesThreadModels() {
    return this.hello?.threadModel === true
  }

  /** An existing thread's agent and login can be switched here too (`setThreadModel` with `backend`). */
  get switchesThreadAgents() {
    return this.hello?.threadAgent === true
  }

  /** A bot chat's message box picks the bot's own agent, login and model here (`setChatModel`). */
  get picksChatModels() {
    return this.hello?.chatModel === true
  }

  /** A thread picked onto its own agent can follow its bot again here (`setThreadModel` with `follow`). */
  get threadsFollowBots() {
    return this.hello?.threadFollow === true
  }

  /** A thread's permissions, Fast mode and compaction change in its model panel here (`setThreadOptions`), and Thread
   *  settings have their own. */
  get changesThreadOptions() {
    return this.hello?.threadOptions === true
  }

  /** A thread can be renamed here (`renameWork`). */
  get renamesThreads() {
    return this.hello?.renameThreads === true
  }

  /** A routine's run takes messages here like any thread (`hello.routineRunsTalk`). */
  get routineRunsTalk() {
    return this.hello?.routineRunsTalk === true
  }

  /** A routine can name the folder its runs work in here (`saveRoutine` with `folder`). */
  get routinesHaveFolders() {
    return this.hello?.routineFolder === true
  }

  /** What the last thread without a bot started on here (agent, login, model, approvals), for the next one to start
   *  on; null when there was none or it can't run now. A host before it doesn't know the call: the app's own default. */
  lastPlainThread(): Promise<ThreadSetup | null> {
    return this.ready().then((c) => c.call<{ setup: ThreadSetup | null }>('lastPlainThread', {})).then((r) => r.setup, () => null)
  }

  /** A thread the user starts with `botId` themselves (null: without a bot, on the agent `setup` names), opened by
   *  `text`, its task on `setup` where that differs from the bot's: where its task is, the bot's (or the box's) id
   *  and the task's. */
  async startThread(botId: string | null, text: string, setup: ThreadSetup = {}, files: OutgoingFile[] = []): Promise<{ botId: string; taskId: string }> {
    // Its files go to the bot first (without one, to the computer's box of threads without a bot).
    const started = await this.withLink(async (c) => {
      const attachments = files.length ? await uploadFiles(c, botId ?? '', files) : undefined
      return c.call<{ botId: string; taskId: string }>('startThread', { ...(botId ? { botId } : {}), text: text.trim(), setup, ...(attachments ? { attachments } : {}) })
    })
    noteActiveDay()
    return started
  }

  /** Whether a bot with a new message moves to the top of this computer's roster; undefined before hello or on older hosts. */
  get autoOrder() {
    return this.hello?.autoOrder
  }

  /** Shown at once, put back if the computer refuses. */
  async setAutoOrder(enabled: boolean) {
    this.showAutoOrder(enabled)
    try {
      await (await this.ready()).call('setAutoOrder', { enabled })
    } catch (e) {
      this.showAutoOrder(!enabled)
      throw e
    }
  }

  /** Shown at once, put back if the computer refuses. */
  async setAutoResend(enabled: boolean) {
    const before = this.autoResend
    this.showAutoResend(enabled)
    try {
      await (await this.ready()).call('setAutoResend', { enabled })
    } catch (e) {
      if (before !== undefined) this.showAutoResend(before)
      throw e
    }
  }

  /** Shown at once, put back if the computer refuses. */
  async setBotThreadStatus(enabled: boolean) {
    const before = this.botThreadStatus
    this.showBotThreadStatus(enabled)
    try {
      await (await this.ready()).call('setBotThreadStatus', { enabled })
    } catch (e) {
      if (before !== undefined) this.showBotThreadStatus(before)
      throw e
    }
  }

  /** Days after a thread last ended that this computer deletes it (0: never); undefined before hello or on older hosts. */
  get threadKeepDays() {
    return this.hello?.threadKeepDays
  }

  /** Shown at once, put back if the computer refuses. */
  async setThreadKeepDays(days: number) {
    const before = this.hello?.threadKeepDays
    this.showThreadKeepDays(days)
    try {
      const res = await (await this.ready()).call<{ days: number }>('setThreadKeepDays', { days })
      this.showThreadKeepDays(res.days)
    } catch (e) {
      if (before !== undefined) this.showThreadKeepDays(before)
      throw e
    }
  }

  /** The Threads list's first page of older threads on this computer, once. */
  loadFirstOlderThreads() {
    if (!this.olderThreads.started) this.loadOlderThreads()
  }

  /** The Threads list's next page of older threads, as the list reaches its end. Only while connected to a host that
   * lists them. */
  loadOlderThreads() {
    const link = this.acceptedThreadLink()
    if (this.hello?.threadKeepDays === undefined || !link) return
    this.olderThreads
      .loadNext((before) => link.stream.client.call('olderThreads', before === undefined ? {} : { before }),
        () => sameDraftLink(this.acceptedThreadLink(), link))
      .then((accepted) => {
        if (!accepted || !sameDraftLink(this.acceptedThreadLink(), link)) return
        this.archivedDraftLink = link
        this.offerThreadRecalls()
        this.checkThreadUnqueues()
        this.changed()
        this.scheduleSave()
      })
      .catch((e: unknown) => this.setError(errorText(e)))
  }

  /** Whether the Threads page can show `botId`'s thread `taskId`: in the bot's work, else found among the older threads;
   * one that is gone says so. */
  async findThread(botId: string, taskId: string): Promise<boolean> {
    if (this.bots.get(botId)?.work.some((t) => t.id === taskId)) return true
    try {
      const found = this.hello?.threadKeepDays !== undefined && await this.olderThreads.find(taskId, async (before) =>
        (await this.ready()).call('olderThreads', { botId, ...(before === undefined ? {} : { before }) }))
      if (!found) this.setError(trNow('That thread is no longer here'))
      return found
    } catch (e) {
      this.setError(errorText(e))
      return false
    }
  }

  /** The user's name for this computer, empty for its hostname (a cloud computer is named in Codync Cloud). */
  async setComputerName(name: string) {
    try {
      const res = await (await this.ready()).call<{ name: string }>('setComputerName', { name })
      this.setHostName(res.name)
    } catch (e) {
      this.setError(errorText(e))
    }
  }

  /** Deletes the credentials saved on this computer, for one whose key is gone; agents' own sign-ins stay. */
  async resetCredentials() {
    try {
      const res = await (await this.ready()).call<{ backends: Hello['backends'] }>('resetCredentials', {}, 60_000)
      this.showBackends(res.backends)
    } catch (e) {
      this.setError(errorText(e))
    }
  }

  /** Toggles the user's reaction; shown at once, then replaced by the host's copy. */
  react(entry: Entry, emoji: string) {
    const list = this.entries.get(entry.botId)
    const i = list?.findIndex((e) => e.id === entry.id) ?? -1
    if (!list || i < 0) return
    const reactions = [...(list[i]!.data.reactions ?? [])]
    const at = reactions.indexOf(emoji)
    if (at >= 0) reactions.splice(at, 1)
    else reactions.push(emoji)
    const next = [...list]
    next[i] = { ...next[i]!, data: { ...next[i]!.data, reactions } }
    this.entries.set(entry.botId, next)
    this.changed()
    const epoch = this.mirrorEpoch
    void this.perform(async (c) => {
      if (epoch !== this.mirrorEpoch) return
      try {
        const res = await c.call<{ entry: Entry }>('react', { entryId: entry.id, emoji })
        if (epoch !== this.mirrorEpoch) return
        this.upsert(res.entry)
        this.changed()
      } catch (error) {
        if (epoch === this.mirrorEpoch) throw error
      }
    })
  }

  /** A card's button: `entry` shows `choice` as answering (its spinner) while `op` runs. */
  private answer(entry: Entry, choice: string, op: (c: HostClient) => Promise<unknown>) {
    if (this.answering.has(entry.id)) return
    this.answering.set(entry.id, choice)
    this.changed()
    void (async () => {
      try {
        await this.withLink(op, true)
      } catch (error) {
        this.lastError = error instanceof Error ? error.message : String(error)
      }
      this.answering.delete(entry.id)
      this.changed()
    })()
  }

  respond(entry: Entry, option: string | null) {
    this.answer(entry, option ?? '', async (c) => {
      await c.call('respondPermission', { entryId: entry.id, optionId: option })
      // The card's own update follows on the events stream; hold the spinner until then.
      await sleep(2000)
    })
  }

  /** Answers a folder trust card (an agent refused a folder it doesn't trust): Trust starts the agent trusting it and
   *  resends the held messages; Not now leaves it untrusted. The card's own update follows on the events stream. */
  answerFolderTrust(entry: Entry, trust: boolean) {
    this.answer(entry, trust ? 'trust' : 'notNow', (c) => c.call('answerFolderTrust', { entryId: entry.id, trust }, 120_000))
  }

  /** Presses one of a choice card's options (`request_decision`): the choice reaches the bot (or the thread that
   *  asked) as the user's next message, from the computer. */
  decide(entry: Entry, option: string) {
    this.answer(entry, option, async (c) => {
      await c.call('respondDecision', { entryId: entry.id, option })
      // The card's own update follows on the events stream; hold the spinner until then.
      await sleep(2000)
    })
  }

  /** Has a queued message handled now (`steer`): the computer's update takes it out of the queue. One in a
   *  `thread` is named by its bot and task, never by its own id. */
  steer(entry: Entry, thread?: ThreadRef) {
    if (thread && this.threadUnqueuePending(entry)) return
    this.answer(entry, 'steer', (c) => c.call('steer', { botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id }))
  }

  /** Edit on a queued message (`recallQueued`): once the computer takes it out of the queue, its words go to the message
   *  box `draftKey` before what was there, its files with the box's (still on the computer, sent again by id), and
   *  what was pasted goes with the next send. Its quote comes back for the caller (`restoreReply`). Too late (the
   *  agent has it) or gone, the box stays and the reason shows. Its row's buttons wait meanwhile. */
  recallQueued(entry: Entry, { thread, draftKey, via = 'button', restoreReply }: {
    thread?: ThreadRef; draftKey: string; via?: 'button' | 'key'; restoreReply?: (quote: ReplyQuote) => void
  }) {
    if (thread) return this.recallThreadQueued(entry, thread, draftKey, via)
    const draftMerged = !!this.composerDrafts.get(draftKey).trim() || this.draftFiles.get(draftKey).length > 0
    this.answer(entry, 'edit', async (c) => {
      const res = await c.call<RecallAnswer>('recallQueued', {
        botId: entry.botId, entryId: entry.id, via, draftMerged,
      })
      if (res.refused) {
        this.lastError = trNow(refusalText(res.refused))
        return
      }
      this.refill(res, { draftKey, via, restoreReply })
    })
    return true
  }

  private recallThreadQueued(entry: Entry, thread: ThreadRef, draftKey: string, via: 'button' | 'key') {
    if (this.threadDraftRestorePending(draftKey) || this.threadDraftBusy.has(draftKey) ||
        this.answering.has(entry.id) || this.threadUnqueuePending(entry)) return false
    const threadId = entry.botId
    const link = this.threadDraftLink(thread, threadId)
    const held = this.composerDrafts.threadRecalls(draftKey)
    const unconfirmed = "Couldn't confirm the queued message on this thread."
    if (draftKey !== threadDraftKey(thread) || !link || !held || held.some((origin) => !this.matchesThreadRecall(origin, thread, threadId, link)) ||
        !entry.id || entry.kind !== 'user' || entry.data.status !== 'queued' || entry.data.removed || entry.data.steering ||
        !Number.isSafeInteger(entry.seq) || entry.seq <= 0 || entry.seq >= Number.MAX_SAFE_INTEGER) {
      this.setThreadDraftStatus(draftKey, unconfirmed)
      return false
    }
    if (held.some((origin) => origin.entryId === entry.id)) {
      this.setThreadDraftStatus(draftKey, 'This message is already in your draft. Press Send to check it.')
      return false
    }
    const origin: RecalledThreadEntry = { ...thread, threadId, computerId: link.computerId, hostId: link.stream.hostId, entryId: entry.id, seq: entry.seq }
    if ([...this.threadRecallReceipts].some(({ origin: pending }) =>
      pending.entryId === origin.entryId && this.matchesThreadRecall(pending, thread, threadId, link))) return false
    const shelf = this.draftFiles
    this.threadDraftBusy.add(draftKey)
    this.answering.set(entry.id, 'edit')
    this.setThreadDraftStatus(draftKey)
    void (async () => {
      try {
        await shelf.ready
        if (!this.threadDraftLinkCurrent(thread, threadId, link)) return this.setThreadDraftStatus(draftKey, unconfirmed)
        const draftMerged = !!this.composerDrafts.get(draftKey).trim() || this.draftFiles.get(draftKey).length > 0
        const res = await this.recallOn(link.stream, origin, via, draftMerged)
        if (this.retired || shelf !== this.draftFiles) return
        if (!recalledMessage(res)) {
          if (this.threadDraftLinkCurrent(thread, threadId, link)) this.setThreadDraftStatus(draftKey, res?.refused ? refusalText(res.refused) : unconfirmed)
          return
        }
        const receipt = { origin, answer: res, via, link }
        this.threadRecallReceipts.add(receipt)
        this.offerThreadRecalls(receipt)
      } catch (error) {
        if (shelf === this.draftFiles && this.threadDraftLinkCurrent(thread, threadId, link)) {
          this.setThreadDraftStatus(draftKey, unknownMethod(error) ? UPDATE_HOST : unconfirmed)
        }
      } finally {
        this.threadDraftBusy.delete(draftKey)
        this.answering.delete(entry.id)
        this.changed()
      }
    })()
    return true
  }

  private offerThreadRecalls(reply?: ThreadRecallReceipt) {
    for (const receipt of this.threadRecallReceipts) {
      const { origin, answer, via, link: recalledOn } = receipt
      const link = this.acceptedThreadLink()
      if (!link || !matchesRecallHost(origin, link)) continue
      const task = this.currentDraftTask(origin, link)
      if (!task?.thread) continue
      if (task.thread !== origin.threadId) {
        this.threadRecallReceipts.delete(receipt)
        void this.parkMovedThreadRecall(origin, answer)
        continue
      }
      if (!task.talk) continue
      const draftKey = threadDraftKey(origin)
      const held = this.composerDrafts.threadRecalls(draftKey)
      if (!held || held.some((recall) => !this.matchesThreadRecall(recall, origin, origin.threadId, link))) continue
      this.threadRecallReceipts.delete(receipt)
      if (held.some((recall) => recall.entryId === origin.entryId && recall.seq === origin.seq)) continue
      const uninterrupted = sameDraftLink(link, recalledOn)
      // A late reply restores the draft, not proof that its original is absent from the new stream.
      if (receipt === reply && uninterrupted) this.threadDraftProofs.set(origin, link)
      this.refill(answer, { draftKey, via, origin })
      this.setThreadDraftStatus(draftKey)
      if (!uninterrupted) analytics.track({ event: 'thread_recall_recovered_after_reconnect' })
    }
  }

  private async parkMovedThreadRecall(origin: RecalledThreadEntry, answer: RecallAnswer) {
    const shelf = this.draftFiles
    const nonce = crypto.randomUUID()
    try {
      await shelf.keepThreadEdit(nonce, {
        kind: 'moved-recall', nonce, text: answer.text ?? '', files: recalledFiles(answer), recalls: [origin], createdAt: Date.now(),
      })
    } catch {
      if (this.retired || shelf !== this.draftFiles) return
      return this.setError(trNow("Couldn't save the draft on this device. Your text is still here; keep this window open until you send or copy it."))
    }
    if (!this.retired && shelf === this.draftFiles) this.changed()
  }

  private recallOn(stream: Readonly<EventStream>, { botId, taskId, threadId, entryId }: RecalledThreadEntry, via: 'button' | 'key', draftMerged: boolean) {
    return stream.client.call<RecallAnswer>('recallQueuedForEdit', { botId, taskId, expectedThreadId: threadId, entryId, via, draftMerged })
  }

  /** A message back from the computer goes to the box `draftKey`: its words before what was there, its files with
   *  the box's (still on the computer, sent again by id), what was pasted with the next send, and its quote to the
   *  caller (`restoreReply`). */
  private refill(res: RecallAnswer, { origin, draftKey, via, restoreReply }: {
    origin?: RecalledThreadEntry; draftKey: string; via: 'button' | 'key'; restoreReply?: (quote: ReplyQuote) => void
  }) {
    const draft = this.composerDrafts.get(draftKey)
    const text = origin ? [res.text, draft].filter(Boolean).join('\n\n') : refilled(res.text ?? '', draft)
    this.composerDrafts.set(draftKey, text, origin)
    const back = recalledFiles(res, attachmentCache)
    if (back.length) void this.draftFiles.set(draftKey, [...back, ...this.draftFiles.get(draftKey)])
    if (res.pasted?.length) this.recalledPasted.set(draftKey, [...(this.recalledPasted.get(draftKey) ?? []), ...res.pasted])
    if (res.replyTo && !origin) restoreReply?.(res.replyTo)
    this.lastRecall = { draftKey, at: Date.now(), text, via }
  }

  /** ↑ in a box: `last`, the last message queued there, comes back to edit; false when none waits, the host can't or
   *  it is already on its way. */
  recallLast(last: Entry | undefined, opts: { thread?: ThreadRef; draftKey: string; restoreReply?: (quote: ReplyQuote) => void }): boolean {
    if (!last || !canRecall(this.hostVersion?.version) || this.answering.has(last.id) || last.data.steering) return false
    return this.recallQueued(last, { ...opts, via: 'key' })
  }

  /** ↑ in the empty box of `bot`'s own chat right after a Stop (`recallStopped`): the message the Stop interrupted,
   *  with those it dropped from the queue, comes back to the box by a rewind that leaves the folder; false when the
   *  chat wasn't just stopped (anything came after the Stop), the box holds words (a ↑ again after one that filled it
   *  never takes an older stopped turn back) or the host can't. */
  recallStopped(bot: Bot | null | undefined, { draftKey, restoreReply }: { draftKey: string; restoreReply?: (quote: ReplyQuote) => void }): boolean {
    if (!bot || isGroup(bot) || isWorking(bot) || !canRecallStopped(this.hostVersion?.version)) return false
    if (this.composerDrafts.get(draftKey).trim()) return false
    const stopped = stopNotice(this.allEntries(bot.id))
    if (!stopped) return false
    const draftMerged = this.draftFiles.get(draftKey).length > 0
    this.answer(stopped, 'recall', async (c) => {
      const res = await c.call<RecallAnswer>('recallStopped', { botId: bot.id, draftMerged })
      if (res.refused) {
        this.lastError = trNow('Nothing stopped to bring back.')
        return
      }
      this.refill(res, { draftKey, via: 'key', restoreReply })
    })
    return true
  }

  /** What was pasted into recalled messages now in draft `key`, taken for its next send. */
  takeRecalledPasted(key: string): string[] {
    const pasted = this.recalledPasted.get(key) ?? []
    this.recalledPasted.delete(key)
    return pasted
  }

  /** Takes back a queued message. A thread waits for the computer's entry update or confirmation after reconnecting. */
  unqueue(entry: Entry, thread?: ThreadRef) {
    if (thread) {
      void this.unqueueFromThread(entry, thread)
      return
    }
    const show = (e: Entry) => {
      this.upsert(e)
      this.changed()
    }
    show({ ...entry, data: { ...entry.data, status: 'cancelled', removed: true } })
    void this.performWithMirrorUndo(
      (c) => c.call('unqueue', { botId: entry.botId, entryId: entry.id }),
      () => show(entry),
    )
  }

  threadUnqueuePending(entry: Entry): boolean {
    const stream = this.currentEventStream
    const removal = this.threadUnqueues.get(entry.id)
    return !!stream && !!removal && removal.origin.threadId === entry.botId && removal.origin.seq === entry.seq &&
      ((!removal.requestDone && removal.issuedOn === stream) || (removal.read?.stream === stream && removal.read.pending))
  }

  private async unqueueFromThread(entry: Entry, thread: ThreadRef) {
    if (this.retired) return
    const link = this.threadHostLink(this.currentEventStream)
    if (!link) return this.setError(trNow('Try again'))
    if (this.threadUnqueuePending(entry) || this.answering.has(entry.id)) return
    const origin = { ...thread, threadId: entry.botId, entryId: entry.id, seq: entry.seq, hostId: link.stream.hostId, computerId: link.computerId }
    const held = this.threadUnqueueRow(origin)
    if (!entry.id || !Number.isSafeInteger(entry.seq) || entry.seq <= 0 || entry.seq >= Number.MAX_SAFE_INTEGER ||
        !held || !isQueuedUnqueueRow(held) || held.rev !== entry.rev) return
    const removal: ThreadUnqueue = { origin, issuedOn: link.stream, requestDone: false }
    this.threadUnqueues.set(entry.id, removal)
    this.changed()
    try {
      await link.stream.client.call('unqueue', { botId: thread.botId, taskId: thread.taskId, entryId: entry.id })
    } catch (error) {
      if (this.threadUnqueues.get(entry.id) !== removal) return
      if (!(error instanceof HostError && error.isTransient)) this.threadUnqueues.delete(entry.id)
      if (this.currentEventStream === link.stream) this.setError(errorText(error))
    } finally {
      if (this.threadUnqueues.get(entry.id) === removal) {
        removal.requestDone = true
        void this.checkThreadUnqueue(removal)
      }
      if (this.currentEventStream === link.stream) this.changed()
    }
  }

  private threadUnqueueRow({ threadId, entryId, seq }: RecalledThreadEntry) {
    return this.threadEntriesOf(threadId).find((row) => row.id === entryId && row.botId === threadId && row.seq === seq)
  }

  private clearSettledThreadUnqueue(removal: ThreadUnqueue, row: Entry | undefined) {
    if (row && (row === removal.hiddenRow || isQueuedUnqueueRow(row))) return
    this.threadUnqueues.delete(removal.origin.entryId)
  }

  private checkThreadUnqueues() {
    for (const removal of this.threadUnqueues.values()) void this.checkThreadUnqueue(removal)
  }

  private async checkThreadUnqueue(removal: ThreadUnqueue) {
    const { origin } = removal
    const link = this.acceptedThreadLink()
    if (!link || !matchesRecallHost(origin, link)) return
    const task = this.currentDraftTask(origin, link)
    if (task && task.thread !== origin.threadId) {
      this.threadUnqueues.delete(origin.entryId)
      return
    }
    const before = this.threadUnqueueRow(origin)
    if (!before || !isQueuedUnqueueRow(before)) return this.clearSettledThreadUnqueue(removal, before)
    if (!task || !removal.requestDone || link.stream === removal.issuedOn || link.stream === removal.read?.stream) return
    const read = { stream: link.stream, pending: true }
    removal.read = read
    this.changed()
    const current = () => sameDraftLink(this.acceptedThreadLink(), link) && this.threadUnqueues.get(origin.entryId) === removal &&
      this.currentDraftTask(origin, link)?.thread === origin.threadId
    try {
      // This one-row window reaches the original seq; a newest page may not.
      const rows = await link.stream.client.history(origin.threadId, origin.seq + 1, 1)
      const held = this.threadUnqueueRow(origin)
      if (!current() || !held || !isQueuedUnqueueRow(held)) return
      if (!Array.isArray(rows) || rows.length > 1) return
      const [row] = rows
      if (rows.length && (!row || typeof row.id !== 'string' || !row.id.trim() || row.id.startsWith('local-') ||
          row.botId !== origin.threadId || typeof row.kind !== 'string' || !row.kind.trim() ||
          !Number.isSafeInteger(row.seq) || row.seq <= 0 || row.seq > origin.seq ||
          !Number.isSafeInteger(row.rev) || row.rev <= 0 || !row.data || typeof row.data !== 'object' || Array.isArray(row.data) ||
          (row.seq === origin.seq) !== (row.id === origin.entryId))) return
      if (row?.id === origin.entryId) {
        if (row.kind !== 'user' || isTold(row) || this.threadRowSuperseded(row) ||
            (row.data.clientNonce && held.data.clientNonce && row.data.clientNonce !== held.data.clientNonce)) return
        if (row.rev > held.rev && !this.reconcileSavedThreadEdit(row, link.stream, { botId: origin.botId, queueRemoval: true })) {
          this.mergeThread(origin.threadId, [row])
        }
        this.clearSettledThreadUnqueue(removal, this.threadUnqueueRow(origin))
      } else {
        if (held.rev !== before.rev) return
        this.discardUnqueuedThreadRow(removal, held)
      }
    } catch (error) {
      if (current()) console.warn('Could not confirm the thread removal', error)
    } finally {
      read.pending = false
      if (this.currentEventStream === link.stream) this.changed()
    }
  }

  private discardUnqueuedThreadRow(removal: ThreadUnqueue, entry: Entry) {
    const nonce = entry.data.clientNonce
    const held = nonce ? this.unstreamedSends.get(nonce) : undefined
    if (nonce && held?.local.botId === entry.botId && held.thread?.entryId === entry.id && held.thread.seq === entry.seq) {
      this.unstreamedSends.delete(nonce)
    }
    // A pending page can still bring back a higher queued revision for the next stream to check.
    const hiddenRow = { ...entry, data: { ...entry.data, status: 'cancelled', removed: true } }
    removal.hiddenRow = hiddenRow
    this.discardThreadRow(hiddenRow)
  }

  threadDraftRestorePending(key: string) {
    return this.restoredEditShelf !== this.draftFiles && this.composerDrafts.hasEditClaim(key)
  }

  threadDraftStatus(key: string) {
    if (this.threadDraftRestorePending(key)) {
      switch (this.draftFiles.loadState) {
        case 'failed':
        case 'unavailable':
          return trNow("Couldn't restore the saved draft. Sending is paused.")
        case 'retrying':
          return trNow('Retrying…')
        default:
          return trNow('Loading…')
      }
    }
    return this.threadDraftStatuses.get(key)
  }

  private draftRecoveryLink(thread: ThreadRef, threadId: string) {
    if (!this.retired && this.draftFiles.loadState === 'failed' && this.threadDraftRestorePending(threadDraftKey(thread))) {
      return this.threadDraftLink(thread, threadId)
    }
  }

  canRetryThreadDraft(thread: ThreadRef, threadId: string) {
    return !!this.draftRecoveryLink(thread, threadId)
  }

  async retryThreadDraft(thread: ThreadRef, threadId: string, signal?: AbortSignal) {
    const shelf = this.draftFiles
    const link = this.draftRecoveryLink(thread, threadId)
    if (!link) return
    const current = () => !signal?.aborted && !this.retired && this.draftFiles === shelf &&
      this.threadDraftLinkCurrent(thread, threadId, link)
    const retry = shelf.retryLoad(current)
    if (retry) {
      await retry
      if (current()) this.restoreThreadEdits(shelf)
    }
  }

  private setThreadDraftStatus(key: string, message?: string) {
    if (this.retired) return
    if (message) this.threadDraftStatuses.set(key, trNow(message))
    else this.threadDraftStatuses.delete(key)
    this.changed()
  }

  async forgetEmptyThreadDraft(key: string) {
    const recalls = this.composerDrafts.threadRecalls(key)
    if (recalls?.length === 0) return
    const shelf = this.draftFiles
    await shelf.ready
    if (this.retired || shelf !== this.draftFiles || this.composerDrafts.threadRecalls(key) !== recalls ||
        this.threadDraftRestorePending(key) || this.composerDrafts.get(key) || shelf.get(key).length) return
    this.composerDrafts.remove(key)
    this.recalledPasted.delete(key)
    this.setThreadDraftStatus(key)
  }

  private acceptedThreadLink(): ThreadDraftLink | undefined {
    const stream = this.historyStream
    if (stream?.caughtUp && !this.unreadable) return this.threadHostLink(stream)
  }

  private threadHostLink(stream: Readonly<EventStream> | null): ThreadDraftLink | undefined {
    if (!stream || typeof stream.hostId !== 'string' || !stream.hostId || this.live !== stream.client) return
    const hello = this.hello
    const computerId = stream.computerId ?? hello?.computerId ?? this.computer.id
    if (!computerId || computerId !== this.computer.id || (hello?.computerId && hello.computerId !== computerId) ||
        (hello?.hostId && hello.hostId !== stream.hostId)) return
    return { stream, epoch: this.mirrorEpoch, computerId }
  }

  private currentDraftTask(thread: ThreadRef, link: ThreadDraftLink) {
    const bot = this.bots.get(thread.botId)
    if (!bot) return
    return bot.work.find(({ id }) => id === thread.taskId) ??
      (sameDraftLink(this.archivedDraftLink, link) ? this.olderThreads.currentTask(thread.botId, thread.taskId) : undefined)
  }

  private threadDraftLink(thread: ThreadRef, threadId: string): ThreadDraftLink | undefined {
    const link = this.acceptedThreadLink()
    const task = link && this.currentDraftTask(thread, link)
    if (task?.talk && task.thread === threadId) return link
  }

  private threadDraftLinkCurrent(thread: ThreadRef, threadId: string, link: ThreadDraftLink) {
    return sameDraftLink(this.threadDraftLink(thread, threadId), link)
  }

  private matchesThreadRecall(origin: RecalledThreadEntry, thread: ThreadRef, threadId: string, link: ThreadDraftLink) {
    return matchesRecallHost(origin, link) && origin.botId === thread.botId && origin.taskId === thread.taskId && origin.threadId === threadId
  }

  /** Draft kept presents saved edits for manual recovery. */
  movedThreadEdits(thread: ThreadRef, threadId: string) {
    const link = this.acceptedThreadLink()
    return link ? this.movedThreadEditsOn(thread, threadId, link) : []
  }

  private movedThreadEditsOn(thread: ThreadRef, threadId: string, link: ThreadDraftLink) {
    if (!threadId || !sameDraftLink(this.acceptedThreadLink(), link) || this.currentDraftTask(thread, link)?.thread !== threadId) return []
    const matchingOrigin = (recalls: readonly RecalledThreadEntry[]) => {
      const original = recalls[0]
      if (original && recalls.every((origin) => this.matchesThreadRecall(origin, thread, original.threadId, link))) return original
    }
    const edits: Entry[] = []
    for (const [nonce, recalls] of this.threadEditSends) {
      const original = matchingOrigin(recalls)
      if (!original || original.threadId === threadId) continue
      const originalThread = original.threadId
      const local = this.threadEntriesOf(originalThread).find((entry) =>
        entry.botId === originalThread && entry.id === localEntryId(nonce) && entry.data.clientNonce === nonce && entry.kind === 'user' &&
        entry.rev === 0 && entry.data.status === 'failed' && !entry.data.removed)
      if (local) edits.push(local)
    }
    for (const [slot, edit] of this.draftFiles.savedThreadEdits) {
      if (edit.kind !== 'moved-recall') continue
      const original = matchingOrigin(edit.recalls)
      if (!original) continue
      let row = this.parkedRecallRows.get(edit)
      if (!row) {
        row = this.threadDraftEntry(original.threadId, edit.text, edit.files, slot, edit.createdAt)
        this.parkedRecallRows.set(edit, row)
      }
      edits.push(row)
    }
    return edits
  }

  private parkedThreadRecall(entry: Entry) {
    const nonce = entry.data.clientNonce
    const edit = nonce ? this.draftFiles.savedThreadEdits.get(nonce) : undefined
    return edit && this.parkedRecallRows.get(edit) === entry ? edit : undefined
  }

  openMovedThreadEdits(thread: ThreadRef, threadId: string) {
    const link = this.acceptedThreadLink()
    if (!link) return
    const entries = () => this.movedThreadEditsOn(thread, threadId, link)
    if (!entries().length) return
    analytics.track({ event: 'moved_thread_edit_opened' })
    return {
      entries,
      discard: (entry: Entry) => {
        if (!entries().includes(entry)) return
        if (entry.data.clientNonce && this.parkedThreadRecall(entry)) {
          void this.draftFiles.removeThreadEdit(entry.data.clientNonce).then(() => this.changed())
        } else this.discardFromThread(entry)
      },
      saveFile: (entry: Entry, id: string, signal: AbortSignal) =>
        this.saveMovedThreadEditFile(entry, id, link, () => !signal.aborted && entries().includes(entry)),
    }
  }

  private async saveMovedThreadEditFile(entry: Entry, id: string, link: ThreadDraftLink, current: () => boolean): Promise<DownloadOutcome | 'unavailable'> {
    if (!current()) return 'cancelled'
    const attachment = entry.data.attachments?.find((file) => file.id === id)
    const nonce = entry.data.clientNonce
    const files = this.parkedThreadRecall(entry)?.files ?? (nonce ? this.outgoingFiles.get(nonce) : undefined)
    const file = files?.find((file) => file.id === id)
    if (!attachment || !file) return 'unavailable'
    try {
      // Recalled bytes may be cached for previews by ID alone. Read them from the original thread instead.
      const bytes = file.uploaded ? await link.stream.client.readUpload(entry.botId, id, () => {
        if (!current()) throw new DOMException('Draft changed', 'AbortError')
      }) : file.data
      if (!current()) return 'cancelled'
      if (bytes.length !== attachment.size) return 'unavailable'
      return this.fileDownloads.saveBytes(`${entry.id}/${id}`, attachment, bytes, current)
    } catch {
      return current() ? 'unavailable' : 'cancelled'
    }
  }

  /** A restored Edit draft stays in the box until all its original queue entries have been checked. */
  submitThreadDraft(thread: ThreadRef, threadId: string, key: string, text: string, files: OutgoingFile[]) {
    if (key !== threadDraftKey(thread) || this.retired || this.threadDraftBusy.has(key) || (!text.trim() && !files.length) ||
        this.composerDrafts.get(key) !== text || this.draftFiles.get(key) !== files) return Promise.resolve(false)
    if (this.threadDraftRestorePending(key)) return Promise.resolve(false)
    const recalls = this.composerDrafts.threadRecalls(key)
    if (recalls?.length === 0) return this.sendToThread(thread, threadId, text, { files })
    return this.submitThreadEdit(thread, threadId, key, text, files, recalls)
  }

  private async submitThreadEdit(thread: ThreadRef, threadId: string, key: string, text: string, files: OutgoingFile[], recalls: readonly RecalledThreadEntry[] | null) {
    const link = this.threadDraftLink(thread, threadId)
    if (!link || !recalls || !recalls.every((origin) => this.matchesThreadRecall(origin, thread, threadId, link))) {
      this.setThreadDraftStatus(key, DRAFT_UNCONFIRMED)
      return false
    }
    const current = () => this.threadDraftLinkCurrent(thread, threadId, link) && this.composerDrafts.threadRecalls(key) === recalls
    this.threadDraftBusy.add(key)
    try {
      const status = await this.checkThreadRecalls(key, link, recalls, current)
      if (status) return this.keepThreadDraft(key, status === 'checked' ? 'Draft ready. Press Send again.' :
        status === 'sent' ? DRAFT_ALREADY_SENT : status === 'unsupported' ? UPDATE_HOST : DRAFT_UNCONFIRMED)
      await this.draftFiles.ready
      const unchanged = () => this.composerDrafts.get(key) === text && this.draftFiles.get(key) === files
      if (!current()) return this.keepThreadDraft(key, DRAFT_UNCONFIRMED)
      if (!unchanged()) return this.keepThreadDraft(key, 'Your draft changed. Press Send again.')
      const prepared = await this.prepareThreadEdit(thread, threadId, files, { link, recalls }, () => current() && unchanged())
      if (!current() || !unchanged()) return this.keepThreadDraft(key, DRAFT_UNCONFIRMED)
      const shelf = this.draftFiles
      const nonce = crypto.randomUUID()
      if (!this.composerDrafts.claimEdit(key, nonce)) return false
      const edit: SavedThreadEdit = { nonce, text, files, recalls, createdAt: Date.now() }
      try {
        await shelf.keepThreadEdit(nonce, edit)
      } catch (error) {
        this.composerDrafts.releaseEditClaim(key, nonce)
        throw error
      }
      if (!current() || !unchanged() || !this.composerDrafts.claimsEdit(key, nonce) || shelf !== this.draftFiles) {
        await shelf.removeThreadEdit(nonce)
        this.composerDrafts.releaseEditClaim(key, nonce)
        return this.keepThreadDraft(key, DRAFT_UNCONFIRMED)
      }
      this.threadEditSlots.set(nonce, nonce)
      this.clearClaimedEdit(key, nonce)
      this.deliverToThread(thread, this.threadSendEntry(threadId, text, files, nonce, edit.createdAt), files, nonce, false, undefined, prepared)
      this.setThreadDraftStatus(key)
      return true
    } catch (error) {
      return this.keepThreadDraft(key, unknownMethod(error) ? UPDATE_HOST : DRAFT_UNCONFIRMED)
    } finally {
      this.threadDraftBusy.delete(key)
      this.changed()
    }
  }

  private clearClaimedEdit(key: string, slot: string) {
    this.composerDrafts.clearClaimedEdit(key, slot)
    void this.draftFiles.set(key, [])?.then((saved) => {
      if (saved) this.composerDrafts.releaseEditClaim(key, slot)
    })
  }

  private restoreThreadEdits(shelf: DraftFiles) {
    if (!shelf.hasLoaded) return
    const link = this.acceptedThreadLink()
    if (this.retired || shelf !== this.draftFiles || this.restoredEditShelf === shelf || !link) return
    const claims = new Set<string>()
    for (const [slot, edit] of shelf.savedThreadEdits) {
      if (edit.kind === 'moved-recall') continue
      const { nonce, text, recalls, files, createdAt } = edit
      const origin = recalls[0]!
      const { threadId } = origin
      if (!recalls.every((recall) => this.matchesThreadRecall(recall, origin, threadId, link))) continue
      this.threadEditSends.set(nonce, recalls)
      this.threadEditSlots.set(nonce, slot)
      this.outgoingFiles.set(nonce, files)
      const key = threadDraftKey(origin)
      const draftFiles = shelf.get(key)
      if (this.composerDrafts.claimsEdit(key, slot) &&
          (!draftFiles.length || (draftFiles.length === files.length && draftFiles.every((file, i) => file.id === files[i]?.id)))) {
        claims.add(slot)
        this.clearClaimedEdit(key, slot)
      }
      const local = this.threadSendEntry(threadId, text, files, nonce, createdAt, 'failed')
      const saved = this.threadEntriesOf(threadId).find((row) => matchesSavedThreadEdit(row, edit, slot) && !row.data.removed)
      this.threadTranscripts.keepLocal(local)
      if (saved) this.reconcileSavedThreadEdit(saved, link.stream)
    }
    this.composerDrafts.releaseUnmatchedEditClaims(claims)
    this.restoredEditShelf = shelf
    this.changed()
  }

  private matchesEditReceiptScope(nonce: string, stream: Readonly<EventStream>, botId?: string) {
    const origin = this.threadEditSends.get(nonce)?.[0]
    return !origin || (origin.hostId === stream.hostId &&
      origin.computerId === (stream.computerId ?? this.hello?.computerId ?? this.computer.id) &&
      (botId === undefined || origin.botId === botId))
  }

  private reconcileSavedThreadEdit(entry: Entry, stream: Readonly<EventStream>, {
    live = false, botId, queueRemoval = false,
  }: { live?: boolean; botId?: string; queueRemoval?: boolean } = {}) {
    for (const [nonce, slot] of this.threadEditSlots) {
      const edit = this.draftFiles.savedThreadEdits.get(slot)
      if (!edit || !matchesSavedThreadEdit(entry, edit, slot) || !this.matchesEditReceiptScope(nonce, stream, botId)) continue
      if (!stream.caughtUp || this.threadRowSuperseded(entry)) return true
      const local = this.threadEntriesOf(entry.botId).find((row) => row.id === localEntryId(nonce) && !row.data.removed) ??
        this.unstreamedSends.get(nonce)?.local ?? this.threadSendEntry(entry.botId, edit.text, edit.files, nonce, edit.createdAt, 'failed')
      this.threadSendReceipts.delete(nonce)
      if (!acceptsThreadEdit(entry)) {
        this.unstreamedSends.delete(nonce)
        const cancelled = entry.data.status === 'cancelled' && (live || queueRemoval || !entry.data.removed)
        if (cancelled || (entry.data.removed && typeof entry.data.recalled === 'number')) {
          this.mergeThread(entry.botId, [entry])
          this.discardFromThread(local)
          return true
        }
        if (entry.data.removed || (entry.data.status === 'failed' && !entry.data.steering &&
            !('planFeedback' in entry.data) && !('planFeedbackSending' in entry.data))) {
          this.threadSendRejections.set(nonce, { entry, stream })
        }
        this.threadTranscripts.keepLocal({ ...local, data: { ...local.data, status: 'failed' } }, entry.id)
      } else {
        this.threadSendRejections.delete(nonce)
        if (live && entry.data.status !== 'queued') {
          this.unstreamedSends.delete(nonce)
          this.forgetThreadSend(nonce)
        } else {
          this.keepUnstreamedSend(entry, local, stream, edit.recalls[0]!.botId)
        }
        noteActiveDay()
        this.threadTranscripts.keepLocal(entry, local.id)
      }
      this.changed()
      return true
    }
    return false
  }

  private keepThreadDraft(key: string, message: string): false {
    if (this.composerDrafts.threadRecalls(key)?.length !== 0) this.setThreadDraftStatus(key, message)
    return false
  }

  private async prepareThreadEdit(thread: ThreadRef, threadId: string, files: OutgoingFile[], write: ThreadEditWrite, current: () => boolean): Promise<PreparedThreadSend> {
    const target = { taskId: thread.taskId, expectedThreadId: threadId, guarded: true }
    const checkActive = () => { if (!current()) throw new Error(DRAFT_UNCONFIRMED) }
    const attachments = files.length ? await uploadFiles(write.link.stream.client, thread.botId, files, target, checkActive) : undefined
    return { ...write, attachments }
  }

  private async checkThreadRecalls(key: string, link: ThreadDraftLink, recalls: readonly RecalledThreadEntry[], current: () => boolean) {
    const needsCheck = recalls.filter((origin) => !sameDraftLink(this.threadDraftProofs.get(origin), link))
    if (!needsCheck.length) return
    this.setThreadDraftStatus(key, 'Checking the original message…')
    for (const origin of needsCheck) {
      const result = await this.checkThreadRecall(origin, link.stream, current).catch((error: unknown) =>
        unknownMethod(error) ? 'unsupported' : 'unconfirmed')
      if (!current()) return 'unconfirmed'
      if (result === 'unconfirmed' || result === 'sent' || result === 'unsupported') {
        analytics.track({ event: 'restored_thread_draft_delivery_blocked' })
        return result
      }
      this.threadDraftProofs.set(origin, link)
    }
    return 'checked'
  }

  private async checkThreadRecall(origin: RecalledThreadEntry, stream: Readonly<EventStream>, current: () => boolean) {
    if (!current()) return 'unconfirmed'
    const held = () => this.threadEntriesOf(origin.threadId).find(({ id }) => id === origin.entryId)
    const before = held()
    const rows = await stream.client.history(origin.threadId, origin.seq + 1, 1)
    if (!current()) return 'unconfirmed'
    const delivery = originalDelivery(rows, origin)
    if (delivery === 'absent') {
      const after = held()
      return after && after !== before && !after.data.removed ? 'unconfirmed' : 'absent'
    }
    if (delivery !== 'queued' && delivery !== 'sent') return delivery
    if (rows[0] && this.threadRowSuperseded(rows[0])) return 'unconfirmed'
    if (delivery === 'sent') return 'sent'
    const answer = await this.recallOn(stream, origin, 'button', true)
    if (!current()) return 'unconfirmed'
    if (answer?.refused === 'sent') return 'sent'
    return recalledMessage(answer) ? 'absent' : 'unconfirmed'
  }

  /**
   * Writes to the thread of the bot's task (`send` with `taskId`): the message shows in the thread's transcript at
   * once, and the computer's own entry replaces it (queued while the thread's turn runs; the first one to an ended
   * task reopens it). A refusal leaves it as failed and says why.
   */
  sendToThread(thread: ThreadRef, threadId: string, text: string, { files = [], nonce = crypto.randomUUID() }: { files?: OutgoingFile[]; nonce?: string } = {}) {
    if (!text.trim() && !files.length) return
    this.deliverToThread(thread, this.threadSendEntry(threadId, text, files, nonce), files, nonce, false)
  }

  private threadSendEntry(threadId: string, text: string, files: OutgoingFile[], nonce: string, createdAt = Date.now(), status = 'sending'): Entry {
    return this.threadDraftEntry(threadId, text.trim(), files, nonce, createdAt, status)
  }

  private threadDraftEntry(threadId: string, text: string, files: OutgoingFile[], nonce: string, createdAt: number, status?: string): Entry {
    const data: Entry['data'] = { text, status, clientNonce: nonce }
    if (files.length) {
      data.attachments = files.map((f) => ({ id: f.id, name: f.name, size: fileSize(f) }))
    }
    return { id: localEntryId(nonce), seq: Number.MAX_SAFE_INTEGER, botId: threadId, rev: 0, kind: 'user', turn: 0, data, createdAt, updatedAt: 0 }
  }

  private deliverToThread(thread: ThreadRef, local: Entry, files: OutgoingFile[], nonce: string, guardNextAttempt: boolean, removal?: ThreadSendRejection, prepared?: PreparedThreadSend) {
    if (this.retired) return
    const threadId = local.botId
    const epoch = this.mirrorEpoch
    this.threadSendReceipts.delete(nonce)
    if (files.length) this.outgoingFiles.set(nonce, files)
    if (prepared) this.threadEditSends.set(nonce, prepared.recalls)
    this.threadTranscripts.keepLocal(local)
    if (!prepared) this.changed()
    const target = { taskId: thread.taskId, expectedThreadId: threadId }
    let replacementStream: Readonly<EventStream> | undefined
    const deliver = async (c: HostClient) => {
      const checkActive = () => {
        this.checkMirror(epoch)
        if (!this.holdsThreadSend(local)) throw new Error(trNow('Try again'))
        if (replacementStream && this.currentEventStream !== replacementStream) throw new Error(trNow('Try again'))
      }
      checkActive()
      const guarded = !!prepared || guardNextAttempt
      guardNextAttempt = true
      const pending = this.outgoingFiles.get(nonce)
      const attachments = prepared ? prepared.attachments :
        pending ? await uploadFiles(c, thread.botId, pending, { ...target, guarded }, checkActive) : undefined
      checkActive()
      const stream = this.currentEventStream
      if (stream?.client !== c) throw HostError.unreachable()
      if (prepared && !this.threadDraftLinkCurrent(thread, threadId, prepared.link)) throw HostError.unreachable()
      if (removal?.stream === stream && stream.caughtUp && this.threadSendRejections.get(nonce) === removal) {
        const old = local
        const fresh = crypto.randomUUID()
        local = { ...old, id: localEntryId(fresh), data: { ...old.data, clientNonce: fresh } }
        if (pending) this.outgoingFiles.set(fresh, pending)
        this.forgetThreadSend(nonce)
        nonce = fresh
        replacementStream = stream
        this.threadTranscripts.keepLocal(local, old.id)
        this.changed()
      }
      removal = undefined
      const method = guarded ? 'sendToExpectedThread' : 'send'
      const { entry } = await c.call<{ entry: Entry }>(method, { botId: thread.botId, ...target, text: local.data.text, clientNonce: nonce, ...(attachments ? { attachments } : {}) })
      return { entry, stream }
    }
    // A reconnect cannot replay an edited write without checking the original again.
    const delivery = prepared ? deliver(prepared.link.stream.client) : this.withLink(deliver, true)
    if (prepared) this.changed()
    void delivery.then(
      ({ entry, stream }) => {
        if (epoch !== this.mirrorEpoch || !this.holdsThreadSend(local)) return
        if (!entry || !matchesThreadSend(entry, threadId, nonce)) return this.markThreadSendFailed(local)
        if (this.currentEventStream === stream) {
          this.finishThreadReceipt(thread.botId, local, nonce, entry, stream)
        } else {
          const receipt = { botId: thread.botId, local, entry, hostId: stream.hostId }
          this.threadSendReceipts.set(nonce, receipt)
          void this.settleThreadSend(nonce, receipt)
        }
      },
      (error: unknown) => {
        if (epoch !== this.mirrorEpoch || !this.holdsThreadSend(local)) return
        const message = unknownMethod(error) ? trNow(UPDATE_HOST) : errorText(error)
        this.markThreadSendFailed(local, message)
      },
    )
  }

  private async settleThreadSend(nonce: string, receipt: ThreadSendReceipt) {
    const stream = this.currentEventStream
    if (!stream?.caughtUp || receipt.checkedOn === stream) return
    receipt.checkedOn = stream
    const { entry, local, botId, hostId } = receipt
    const res = stream.hostId === hostId
      ? await stream.client.call<{ entries: Entry[] }>('threadEntries', { botId, threadId: entry.botId }).catch(() => undefined)
      : undefined
    if (this.currentEventStream !== stream || this.threadSendReceipts.get(nonce) !== receipt) return
    this.threadSendReceipts.delete(nonce)
    if (!this.holdsThreadSend(local)) return
    const saved = res?.entries.find((e) => matchesThreadSend(e, local.botId, nonce) && e.id === entry.id && e.seq === entry.seq)
    if (saved) this.finishThreadReceipt(botId, local, nonce, saved, stream)
    else this.markThreadSendFailed(local)
  }

  private threadRowSuperseded(entry: Entry) {
    const rejection = entry.data.clientNonce ? this.threadSendRejections.get(entry.data.clientNonce) : undefined
    const rejected = rejection?.stream === this.currentEventStream ? rejection?.entry : undefined
    const held = this.threadEntriesOf(entry.botId).find(({ id }) => id === entry.id)
    return [rejected, held].some((row) => row && row.botId === entry.botId && row.id === entry.id && row.seq === entry.seq &&
      (row.rev > entry.rev || (row.rev === entry.rev &&
        ((row.data.removed && !entry.data.removed) || (row === rejected && row.data.status === 'failed' && acceptsThreadEdit(entry))))))
  }

  private holdsThreadSend(local: Entry) {
    return !this.retired && this.threadEntriesOf(local.botId).includes(local)
  }

  private forgetThreadSend(nonce: string) {
    const slot = this.threadEditSlots.get(nonce)
    if (slot) {
      const edit = this.draftFiles.savedThreadEdits.get(slot)
      for (const prior of edit?.prior ?? []) this.threadSendRejections.delete(prior.nonce)
      this.threadSendRejections.delete(slot)
      this.threadEditSlots.delete(nonce)
      void this.draftFiles.removeThreadEdit(slot)
    }
    this.outgoingFiles.delete(nonce)
    this.threadSendReceipts.delete(nonce)
    this.threadSendRejections.delete(nonce)
    this.threadEditSends.delete(nonce)
  }

  private finishThreadReceipt(botId: string, local: Entry, nonce: string, entry: Entry, stream: Readonly<EventStream>) {
    if (this.reconcileSavedThreadEdit(entry, stream, { botId })) return
    if (this.threadEditSlots.has(nonce)) return this.markThreadSendFailed(local)
    if (this.threadRowSuperseded(entry)) return this.markThreadSendFailed(local)
    if (entry.data.removed) {
      this.mergeThread(local.botId, [entry])
      if (typeof entry.data.recalled === 'number') return this.discardFromThread(local)
      this.threadSendRejections.set(nonce, { entry, stream })
      return this.markThreadSendFailed(local)
    }
    this.keepUnstreamedSend(entry, local, stream, botId)
    noteActiveDay()
    this.forgetThreadSend(nonce)
    this.mergeThread(local.botId, [entry])
    this.changed()
  }

  private markThreadSendFailed(local: Entry, message?: string) {
    this.threadTranscripts.keepLocal({ ...local, data: { ...local.data, status: 'failed' } })
    if (message === undefined) this.changed()
    else this.setError(message)
  }

  /** Resend to the original thread, reusing the nonce while the previous attempt is uncertain. */
  resendToThread(thread: ThreadRef, entry: Entry) {
    const held = this.threadEntriesOf(entry.botId).find((e) => e.id === entry.id && e.rev === 0 && e.data.status === 'failed' && !e.data.removed)
    const nonce = held?.data.clientNonce
    if (!held || !nonce) return
    const files = filesToResend(held, this.outgoingFiles)
    if (!files) return this.setError(trNow("This message's files aren't on this device anymore. Delete it and attach them again."))
    const recalls = this.threadEditSends.get(nonce)
    if (recalls) return void this.resendThreadEdit(thread, held, files, nonce, recalls)
    this.deliverToThread(thread, { ...held, data: { ...held.data, status: 'sending' } }, files, nonce, true, this.threadSendRejections.get(nonce))
  }

  private async previousThreadEditReceipt(thread: ThreadRef, link: ThreadDraftLink, slot: string, edit: SavedThreadEdit, current: () => boolean) {
    const threadId = edit.recalls[0]!.threadId
    const client = link.stream.client
    const matches = (row: Entry) => acceptsThreadEdit(row) && matchesSavedThreadEdit(row, edit, slot) && !this.threadRowSuperseded(row)
    const { entries } = await client.call<{ entries: Entry[] }>('threadEntries', { botId: thread.botId, threadId })
    if (!current()) throw new Error(DRAFT_UNCONFIRMED)
    const recent = entries.find(matches)
    if (recent) return recent

    for (const prior of edit.prior ?? []) {
      if (entries.some((row) => row.id === prior.entryId && row.seq === prior.seq)) continue
      const rows = await client.history(threadId, prior.seq + 1, 1)
      if (!current()) throw new Error(DRAFT_UNCONFIRMED)
      const earlier = rows.find((row) => row.id === prior.entryId && row.seq === prior.seq && matches(row))
      if (earlier) return earlier
    }

    // Existing rotated edits have their first nonce in the slot but may lack its row identity.
    if (slot === edit.nonce || edit.prior?.some((row) => row.nonce === slot)) return
    let before = Math.min(...entries.map((row) => row.seq))
    while (Number.isSafeInteger(before) && before > 1) {
      const rows = await client.history(threadId, before, 100)
      if (!current()) throw new Error(DRAFT_UNCONFIRMED)
      const earlier = rows.find(matches)
      if (earlier) return earlier
      const next = Math.min(...rows.map((row) => row.seq))
      if (next >= before) break
      before = next
    }
  }

  private async resendThreadEdit(thread: ThreadRef, held: Entry, files: OutgoingFile[], nonce: string, recalls: readonly RecalledThreadEntry[]) {
    const key = threadDraftKey(thread)
    if (this.threadDraftBusy.has(key)) return
    const threadId = held.botId
    const link = this.threadDraftLink(thread, threadId)
    const unconfirmed = "Couldn't confirm the original message. Your message was kept."
    if (!link || recalls.some((origin) => !this.matchesThreadRecall(origin, thread, threadId, link))) {
      return this.setThreadDraftStatus(key, unconfirmed)
    }
    const current = () => this.threadDraftLinkCurrent(thread, threadId, link) &&
      this.holdsThreadSend(held) && this.threadEditSends.get(nonce) === recalls
    this.threadDraftBusy.add(key)
    try {
      const heldSlot = this.threadEditSlots.get(nonce)
      const slot = heldSlot ?? nonce
      const shelf = this.draftFiles
      const saved = shelf.savedThreadEdits.get(slot)
      if (saved && (saved.prior?.length || slot !== nonce)) {
        const previous = await this.previousThreadEditReceipt(thread, link, slot, saved, current)
        if (previous) {
          this.reconcileSavedThreadEdit(previous, link.stream, { botId: thread.botId })
          return
        }
      }
      const status = await this.checkThreadRecalls(key, link, recalls, current)
      if (status) {
        return this.setThreadDraftStatus(key, status === 'checked' ? 'Message kept. Press Resend to retry.' :
          status === 'sent' ? 'The original message was already sent. Your edit was kept.' :
          status === 'unsupported' ? UPDATE_HOST : unconfirmed)
      }
      if (!current()) throw new Error(DRAFT_UNCONFIRMED)
      const prepared = await this.prepareThreadEdit(thread, threadId, files, { link, recalls }, current)
      if (!current()) throw new Error(DRAFT_UNCONFIRMED)
      const rejection = this.threadSendRejections.get(nonce)
      const replacement = rejection?.stream === link.stream ? rejection : undefined
      const retryNonce = replacement ? crypto.randomUUID() : nonce
      if (!saved || replacement) {
        const edit = saved ?? { nonce, text: held.data.text ?? '', files, recalls, createdAt: held.createdAt }
        const next = replacement ? {
          ...edit, nonce: retryNonce,
          prior: [...(edit.prior ?? []), { nonce, entryId: replacement.entry.id, seq: replacement.entry.seq }],
        } : edit
        await shelf.keepThreadEdit(slot, next)
        if (!current() || (replacement && this.threadSendRejections.get(nonce) !== replacement)) {
          if (this.threadEditSlots.get(nonce) === heldSlot) {
            if (saved) await shelf.keepThreadEdit(slot, saved)
            else await shelf.removeThreadEdit(slot)
          }
          throw new Error(DRAFT_UNCONFIRMED)
        }
      }
      const sending = { ...held, id: localEntryId(retryNonce), data: { ...held.data, status: 'sending', clientNonce: retryNonce } }
      if (replacement) {
        this.threadEditSlots.delete(nonce)
        this.forgetThreadSend(nonce)
        this.threadSendRejections.set(nonce, replacement)
        this.threadTranscripts.keepLocal(sending, held.id)
      }
      this.threadEditSlots.set(retryNonce, slot)
      this.deliverToThread(thread, sending, files, retryNonce, true, undefined, prepared)
      this.setThreadDraftStatus(key)
    } catch (error) {
      this.setThreadDraftStatus(key, unknownMethod(error) ? UPDATE_HOST : unconfirmed)
    } finally {
      this.threadDraftBusy.delete(key)
      this.changed()
    }
  }

  /** Takes a message that never reached the thread out of its transcript. */
  discardFromThread(entry: Entry) {
    this.discardThreadRow({ ...entry, data: { ...entry.data, removed: true } })
  }

  private discardThreadRow(entry: Entry) {
    if (entry.data.clientNonce) this.forgetThreadSend(entry.data.clientNonce)
    this.mergeThread(entry.botId, [entry])
    this.changed()
  }

  /** Saves the user's version of a handoff that hasn't been sent; whether it did. */
  async editHandoff(entry: Entry, text: string) {
    try {
      await this.withLink((c) => c.call('editHandoff', { entryId: entry.id, text }), true)
      return true
    } catch (error) {
      this.lastError = error instanceof Error ? error.message : String(error)
      this.changed()
      return false
    }
  }

  /** Carries on with the bot's current conversation instead of the handoff. */
  keepConversation(entry: Entry) {
    this.answer(entry, 'handoff', (c) => c.call('keepConversation', { entryId: entry.id }))
  }

  /** Runs a failed routine run's work again, from its notice; the notice's update drops the button. */
  retryRoutineRun(entry: Entry) {
    const runId = entry.data.runId
    if (runId) this.answer(entry, 'retry', (c) => c.call('retryRoutineRun', { botId: entry.botId, runId }))
  }

  /** Continue on a chain paused near its usage limit: the bot gets "Continue" from the user; the notice's update drops the button. */
  continueChain(entry: Entry) {
    this.answer(entry, 'continue', (c) => c.call('continueChain', { entryId: entry.id }))
  }

  /** The roster's "Mark as read": cards still waiting on the user stay counted until they're answered. */
  markAllRead(botId: string) {
    const bot = this.bots.get(botId)
    if (!bot || unseen(bot) <= 0) return
    this.bots.set(botId, { ...bot, unread: bot.waiting, dot: bot.waiting > 0 ? 'needsYou' : null })
    this.changed()
    void this.perform((c) => c.call('markRead', { botId }), true)
  }

  private patchBot(bot: Bot, change: Partial<BotDraft>) {
    const current = this.bots.get(bot.id)
    if (current) this.bots.set(bot.id, { ...current, ...change } as Bot)
    this.changed()
    void this.perform((c) => c.call('updateBot', { ...updatePayload(bot), ...change }), true)
  }

  setPinned(bot: Bot, pinned: boolean) {
    this.patchBot(bot, { pinned })
  }

  /** Whether the bot may see and use the computer's screen. */
  setComputer(bot: Bot, computer: boolean) {
    this.patchBot(bot, { computer })
  }

  /** Whether the bot uses the memory all bots share. */
  setSharedMemory(bot: Bot, sharedMemory: boolean) {
    this.patchBot(bot, { sharedMemory })
  }

  /** Whether the bot's harness keeps its own memory on beside Codync's. */
  setHarnessMemory(bot: Bot, harnessMemory: boolean) {
    this.patchBot(bot, { harnessMemory })
  }

  /** A memory setting of the bot's: Codync's own memory, remembering the person, or how dreaming runs. */
  setMemorySetting(bot: Bot, patch: Pick<Partial<BotDraft>, 'codyncMemory' | 'rememberPerson' | 'dreamAgent' | 'dreamModelRule' | 'dreamModels' | 'dreamIdleMinutes' | 'dreamBatch'>) {
    this.patchBot(bot, patch)
  }

  /** Makes `bot` the lead, in place of the one before; a refusal gives the star back. */
  setLead(bot: Bot) {
    const before = [...this.bots.values()].find((b) => b.lead)?.id
    const show = (lead: string | undefined) => {
      for (const [id, b] of this.bots) this.bots.set(id, { ...b, lead: id === lead })
      this.changed()
    }
    show(bot.id)
    void this.performWithMirrorUndo((c) => c.call('setLead', { botId: bot.id }), () => show(before))
  }

  /** Whether the chat uses the default project's agent settings: from its switch in settings, shown at once (a
   * refusal turns it back), or from the chat's `offer` notice, whose buttons wait on the host. */
  setProjectSettings(bot: Bot, on: boolean, offer?: Entry) {
    const op = async (c: HostClient) => {
      const res = await c.call<{ bot: Bot }>('setProjectSettings', { botId: bot.id, on, ...(offer ? { via: 'offer' } : {}) })
      this.putHostBot(normalizeBot(res.bot))
      this.changed()
    }
    if (offer) {
      this.answer(offer, on ? 'on' : 'off', op)
      return
    }
    const show = (settings: Bot['projectSettings']) => {
      const current = this.bots.get(bot.id)
      if (current) this.bots.set(bot.id, { ...current, projectSettings: settings })
      this.changed()
    }
    const before = bot.projectSettings
    if (before) show({ ...before, state: on ? 'on' : 'off' })
    void this.perform(op, true, () => show(before))
  }

  private showSandbox(botId: string, sandbox: Bot['sandbox']) {
    const current = this.bots.get(botId)
    if (current) this.bots.set(botId, { ...current, sandbox })
    this.changed()
  }

  /** The bots whose Sandbox change the host hasn't answered yet. */
  readonly sandboxSaving = new Set<string>()

  /** The bot's Sandbox setting, saved at once; the host refuses what can't be held, with the reason. One change at a
   *  time: each list goes out whole, so a second one made of a list still being saved would undo or repeat the first. */
  setBotSandbox(bot: Bot, change: SandboxChange, onRefused?: () => void) {
    if (this.sandboxSaving.has(bot.id)) return
    this.sandboxSaving.add(bot.id)
    const before = bot.sandbox
    if (before) this.showSandbox(bot.id, sandboxWhileSaving(before, change))
    void this.perform(async (c) => {
      const res = await c.call<{ bot: Bot }>('setBotSandbox', { botId: bot.id, change })
      this.putHostBot(normalizeBot(res.bot))
      this.changed()
    }, true, () => { this.showSandbox(bot.id, before); onRefused?.() }).finally(() => {
      this.sandboxSaving.delete(bot.id)
      this.changed()
    })
  }

  /** The bot's sandbox as it is now: the agent's own settings change without the host knowing. */
  refreshBotSandbox(bot: Bot) {
    void this.perform(async (c) => {
      const res = await c.call<{ bot: Bot }>('botSandbox', { botId: bot.id })
      this.showSandbox(bot.id, normalizeBot(res.bot).sandbox)
    })
  }

  setHidden(bot: Bot, hidden: boolean) {
    if (hidden) {
      this.discardCompletion(bot.id)
      this.discardRoomFailures(bot.id)
      this.discardDirectFailure(bot.id)
    }
    this.patchBot(bot, { hidden })
  }

  setFastMode(bot: Bot, fastMode: boolean) {
    this.patchBot(bot, { fastMode })
  }

  /** The roster as the user dragged it, top first: shown at once, then saved on the host. */
  reorder(ids: string[]) {
    // An order the host already has: nothing to tell it.
    const roster = this.roster
    if (ids.length === roster.length && ids.every((id, index) => id === roster[index].id)) return
    ids.forEach((id, position) => {
      const bot = this.bots.get(id)
      if (bot) this.bots.set(id, { ...bot, position })
    })
    this.changed()
    void this.perform((c) => c.call('reorderBots', { ids }), true)
  }

  delete(bot: Bot) {
    const epoch = this.mirrorEpoch
    // The host's deletion event clears the bot and its drafts.
    void this.perform((c) => {
      this.checkMirror(epoch)
      if (this.currentEventStream?.client !== c) throw new Error(trNow('Try again'))
      return c.call('deleteBot', { botId: bot.id })
    }, true)
  }

  /** Creates a group chat (or opens the one these bots already share) and selects it. */
  async createGroup(name: string, description: string, members: string[]) {
    const draft: GroupDraft = { kind: 'group', name, description, members }
    const bot = await this.saveHostBot('createBot', draft)
    this.selection = bot.id
    this.onRosterChanged?.()
    this.changed()
    return bot
  }

  async updateGroup(draft: GroupDraft) {
    await this.saveHostBot('updateBot', draft)
    this.changed()
  }

  /** Takes one bot out of a group; an automatic "Alice, Bob" name follows the new roster. */
  removeMember(group: Bot, memberId: string) {
    const members = group.members.filter((m) => m !== memberId)
    const autoName = (ids: string[]) => ids.map((id) => this.bots.get(id)?.name).join(', ')
    const name = group.name === autoName(group.members) ? autoName(members) : group.name
    this.bots.set(group.id, { ...group, name, members })
    this.changed()
    const draft: GroupDraft = { id: group.id, kind: 'group', name, description: group.description, members, pinned: group.pinned }
    void this.perform((c) => c.call('updateBot', draft), true)
  }

  /** What a voice call carried, from the computer: the loaded chat may not reach back to it. */
  async callEntries(botId: string, call: string): Promise<Entry[]> {
    return (await (await this.ready()).call<{ entries: Entry[] }>('callEntries', { botId, callId: call })).entries
  }

  /** A thread's transcript, from the computer; it also goes into the watched thread's (`threadEntriesOf`). */
  async loadThread(botId: string, threadId: string): Promise<Entry[]> {
    const epoch = this.mirrorEpoch
    const client = await this.ready()
    this.checkMirror(epoch)
    const stream = this.currentEventStream
    if (stream && stream.client !== client) throw new Error(trNow('Try again'))
    const res = await client.call<{ entries: Entry[] }>('threadEntries', { botId, threadId })
    this.checkMirror(epoch)
    if (this.currentEventStream !== stream) throw new Error(trNow('Try again'))
    this.restoreThreadEdits(this.draftFiles)
    const entries = res.entries.map((e) => ({ ...e, data: e.data ?? {} }))
    const accepted = entries.filter((e) => !this.threadRowSuperseded(e) &&
      (!stream || ((!e.data.clientNonce || this.matchesEditReceiptScope(e.data.clientNonce, stream, botId)) &&
        !this.reconcileSavedThreadEdit(e, stream, { botId }))))
    if (stream) {
      for (const local of unsentEntries(this.threadEntriesOf(threadId))) {
        const nonce = local.data.clientNonce
        if (!nonce || this.threadEditSlots.has(nonce)) continue
        const saved = accepted.find((entry) => matchesThreadSend(entry, threadId, nonce) && !entry.data.removed)
        if (saved) {
          this.keepUnstreamedSend(saved, local, stream, botId)
          noteActiveDay()
          this.forgetThreadSend(nonce)
        }
      }
    }
    this.mergeThread(threadId, accepted)
    this.changed()
    return entries
  }

  /** Plan thread `taskId`'s plan: the latest, or `version`, with every version listed. */
  async readPlan(botId: string, taskId: string, version?: number): Promise<PlanText> {
    const raw = await (await this.ready()).call('readPlan', { botId, taskId, ...(version === undefined ? {} : { version }) })
    return normalizePlanText(raw)
  }

  /** Stops one working task of the bot's box, or all of them without `taskId`. */
  stopWork(botId: string, taskId?: string, via?: 'doubleEsc') {
    void this.perform((c) => c.call('stopWork', { botId, ...(taskId ? { taskId } : {}), ...(via ? { via } : {}) }))
  }

  /** Switches one task's model and its settings, and with `login` its agent and login (the bot's own setup stays): a
   *  running thread restarts its agent on it after the current turn, keeping the conversation (another agent hears a
   *  recap of it; another login of the same one reopens its session where it can). */
  setThreadModel(botId: string, taskId: string, model: ThreadModel, login?: Login): Promise<boolean> {
    const agent = login ? { backend: login.backend, loginProfile: login.loginProfile ?? null } : {}
    return this.queueThreadSave(botId, taskId, (c) => c.call('setThreadModel', { botId, taskId, model, ...agent }))
  }

  /** One thread's saves reach the host in the order picked: a model picked right after an agent goes after it. */
  private queueThreadSave(botId: string, taskId: string, op: (c: HostClient) => Promise<unknown>): Promise<boolean> {
    const key = `${botId}/${taskId}`
    const saved = (this.threadSaves.get(key) ?? Promise.resolve(true)).then(() => this.perform(op))
    this.threadSaves.set(key, saved)
    return saved
  }

  /** The thread follows its bot again: the agent, login and model picked for it go (`setThreadModel` with `follow`). */
  followBot(botId: string, taskId: string): Promise<boolean> {
    return this.queueThreadSave(botId, taskId, (c) => c.call('setThreadModel', { botId, taskId, follow: true }))
  }

  /** Changes one thread's permissions (`mode`), Fast mode or compaction, only the one named: the thread's own, or with
   *  Thread settings on the bot's threads' (the chat stays); `follow` drops what the thread keeps of its own. */
  setThreadOptions(botId: string, taskId: string, options: ThreadOptions): Promise<boolean> {
    return this.queueThreadSave(botId, taskId, (c) => c.call('setThreadOptions', { botId, taskId, ...options }))
  }

  /** The save of each thread's model sent last (`botId/taskId`), which the next one waits for. */
  private threadSaves = new Map<string, Promise<boolean>>()

  /** Moves a waiting task to the front of the box. */
  workFirst(botId: string, taskId: string) {
    void this.perform((c) => c.call('workFirst', { botId, taskId }))
  }

  /** A task the usage guard holds (`waitsForUsage`) starts now beside what runs, or waits first for a seat; nothing
   * gives way to it. */
  workStartAnyway(botId: string, taskId: string) {
    void this.perform((c) => c.call('workStartAnyway', { botId, taskId }))
  }

  /** Starts a waiting task now: the working task `insteadOf` gives way and starts again later (none: the host picks
   * the one that started last). */
  workCutIn(botId: string, taskId: string, insteadOf?: string) {
    void this.perform((c) => c.call('workCutIn', insteadOf ? { botId, taskId, insteadOf } : { botId, taskId }))
  }

  /** Takes a waiting task, or one that ended, out of the box. */
  dropWork(botId: string, taskId: string) {
    // An older thread leaves the list at once; it comes back if the computer refuses.
    void this.perform((c) => c.call('dropWork', { botId, taskId }), false, this.olderThreads.drop(botId, taskId))
  }

  /** Names a task anew; sync brings a recent row with it, and an older thread's is named here once the computer saved it. */
  renameWork(botId: string, taskId: string, title: string) {
    void this.perform((c) => c.call('renameWork', { botId, taskId, title })).then((saved) => {
      if (saved) this.olderThreads.retitle(botId, taskId, title)
    })
  }

  /** Puts a stopped or failed task back in the box, last. */
  retryWork(botId: string, taskId: string) {
    void this.perform((c) => c.call('retryWork', { botId, taskId }))
  }

  /** What `backend` already has in the user's home, not the Codync skills and connectors a bot passes on. */
  async agentGear(backend: string): Promise<{ skills: AgentGearItem[]; connectors: AgentGearItem[]; rules: AgentGearItem[]; plugins: AgentGearItem[] }> {
    const client = this.client
    if (!client) throw new Error("Couldn't load what this agent brings.")
    const value = await client.call<{ skills?: AgentGearItem[]; connectors?: AgentGearItem[]; rules?: AgentGearItem[]; plugins?: AgentGearItem[] }>('agentGear', { backend })
    return { skills: value.skills ?? [], connectors: value.connectors ?? [], rules: value.rules ?? [], plugins: value.plugins ?? [] }
  }

  private mcpCache = new Map<string, AgentMcp>()

  /** The last `agentMcp` answer for a login ('' = the default one), so reopening the card shows it at once. */
  cachedMcp(backend: string, loginProfile: string): AgentMcp | undefined {
    return this.mcpCache.get(`${backend}\n${loginProfile}`)
  }

  /** The MCP servers `backend` has on one login (the host reads them with the agent itself: slow the first time, then cached there). */
  async agentMcp(backend: string, loginProfile: string, refresh = false): Promise<AgentMcp> {
    const client = this.client
    if (!client) throw new Error("Couldn't load this login's connectors.")
    const value = await client.call<AgentMcp>('agentMcp', { backend, loginProfile: loginProfile || null, refresh }, 150_000)
    this.mcpCache.set(`${backend}\n${loginProfile}`, value)
    return value
  }

  async save(draft: BotDraft) {
    const bot = draft.id
      ? await this.saveHostBot('updateBot', { ...draft, model: draft.model ?? null })
      : await this.saveHostBot('createBot', draft)
    this.onRosterChanged?.()
    this.changed()
    return bot
  }

  private async saveHostBot(method: 'createBot' | 'updateBot', draft: BotDraft | GroupDraft) {
    const epoch = this.mirrorEpoch
    const client = await this.ready()
    this.checkMirror(epoch)
    const generation = this.currentEventStream ? this.streamGeneration : null
    const hostId = this.hostId
    const res = await client.call<{ bot: Bot }>(method, draft)
    this.checkMirror(epoch)
    const receipt = normalizeBot(res.bot)
    let snapshot: Bot | undefined
    let revBeforeRead: number | undefined
    if (generation !== this.streamGeneration) {
      const checking = this.streamGeneration
      const current = this.client
      if (!current || !hostId) throw new Error(trNow('Try again'))
      if (method === 'updateBot') {
        revBeforeRead = this.bots.get(receipt.id)?.rev
        snapshot = (await this.readBotSnapshot(current, hostId, receipt.id)) ?? undefined
        if (!snapshot) throw new Error(trNow('Try again'))
      } else {
        const head = await current.call<Pick<Hello, 'hostId' | 'rev'>>('hello')
        if (head.hostId !== hostId || !Number.isSafeInteger(head.rev) || head.rev < receipt.rev) throw new Error(trNow('Try again'))
        await current.library(receipt.id)
      }
      this.checkMirror(epoch)
      if (checking !== this.streamGeneration) throw new Error(trNow('Try again'))
    }
    const bot = snapshot ?? receipt
    const deletionRev = this.deletedBotRevisions.get(bot.id)
    if (deletionRev !== undefined && bot.rev <= deletionRev) throw new Error(trNow('Try again'))
    const present = this.bots.get(bot.id)
    // A snapshot can replace a pre-restore row, but a newer event during the read takes precedence.
    const saved = present && present.rev > bot.rev && (!snapshot || present.rev !== revBeforeRead)
      ? present : this.putHostBot(bot)
    if (snapshot && saved !== present) this.scheduleSave()
    if (saved.rev < receipt.rev) {
      this.onRosterChanged?.()
      this.changed()
      throw new Error(trNow('Try again'))
    }
    return saved
  }

  /** Shows the agent list a call answered with. */
  private showBackends(backends: Hello['backends']) {
    if (!this.hello) return
    this.hello = { ...this.hello, backends }
    this.changed()
  }

  protected override setupFinished() {
    void this.refreshBackends()
  }

  async refreshBackends() {
    if (!this.client || !this.hello) return
    try {
      this.showBackends((await this.client.call<{ backends: Hello['backends'] }>('refreshBackends', {}, 60_000)).backends)
    } catch (error) {
      console.warn('refreshBackends failed', error)
    }
  }

  /** A new login profile for agent `backend`. An `account` one is signed out (a `login` setup with it signs it in); an `apiKey` one has no key yet. */
  async addLoginProfile(backend: string, kind: LoginProfile['kind']) {
    const added = await (await this.ready()).call<{ loginProfile: LoginProfile; backends: Hello['backends'] }>('addLoginProfile', { backend, kind })
    this.showBackends(added.backends)
    return added.loginProfile.id
  }

  /** Asks the login profile's agent whether it's signed in, and as whom. */
  async checkLoginProfile(backend: string, loginProfile: string) {
    this.showBackends((await (await this.ready()).call<{ backends: Hello['backends'] }>('agentAuth', { backend, loginProfile }, 60_000)).backends)
  }

  /** Has the login profile's agent sign it in itself, in a browser on the computer; answers once that's done. */
  async signInLoginProfile(backend: string, loginProfile: string) {
    this.showBackends((await (await this.ready()).call<{ backends: Hello['backends'] }>('agentAuthenticate', { backend, loginProfile }, 660_000)).backends)
  }

  /** Names a login profile, or with `null` the default one; an empty name clears it. */
  async renameLoginProfile(backend: string, loginProfile: string | null, name: string) {
    this.showBackends((await (await this.ready()).call<{ backends: Hello['backends'] }>('renameLoginProfile', { backend, loginProfile: loginProfile ?? undefined, name })).backends)
  }

  async removeLoginProfile(loginProfile: string) {
    this.showBackends((await (await this.ready()).call<{ backends: Hello['backends'] }>('removeLoginProfile', { loginProfile }, 60_000)).backends)
  }

  /** An API key profile's variables: `vars` as typed (an empty value removes one), and `imported` names whose values the host reads from the login shell now. */
  async setLoginProfileKeys(loginProfile: string, vars: Record<string, string>, imported: string[] = []) {
    this.showBackends((await (await this.ready()).call<{ backends: Hello['backends'] }>('setLoginProfileKeys', { loginProfile, vars, import: imported }, 60_000)).backends)
  }

  /** The names (never the values) of the login shell's variables, which a login profile can import. */
  async loginShellVariables() {
    return (await (await this.ready()).call<{ names: string[] }>('loginShellVariables', {}, 60_000)).names
  }

  async selectWorkspace(path: string) {
    return (await this.ready()).call<{ path: string }>('selectWorkspace', { path })
  }

  async listDirs(path: string | null) {
    return (await this.ready()).call<DirListing>('listDirs', { path })
  }

  /** Whether this computer lists one agent's limits. */
  async setUsageShown(id: string, shown: boolean) {
    this.usage = await (await this.ready()).call<Usage>('setUsageShown', { id, shown })
    this.changed()
  }

  /** The order this computer lists its agents in. */
  setUsageOrder = latestOnly(async (ids: string[]) => {
    this.usage = await (await this.ready()).call<Usage>('setUsageOrder', { ids })
    this.changed()
  })

  async refreshUsage() {
    if (this.retired || !this.client) return
    try {
      this.usage = await this.client.call<Usage>('usage', { refresh: true })
      this.changed()
    } catch (error) {
      console.warn('usage refresh failed', error)
    }
  }

  get historyStream() { return this.refetched ? null : this.currentEventStream }

  /** Whether the page brought any rows, including ones the transcript hides. */
  async loadOlder(botId: string): Promise<boolean> {
    return await this.loadHistoryPage(botId) === 'loaded'
  }

  private async loadHistoryPage(botId: string, signal?: AbortSignal): Promise<'loaded' | 'replaying' | undefined> {
    const stream = this.historyStream
    if (!stream || this.historyComplete.has(botId) || signal?.aborted) return
    const entries = this.entries
    const chat = this.allEntries(botId)
    const first = oldestLoadedSeq(chat) ?? Number.MAX_SAFE_INTEGER
    const pendingAtRequest = new Map<string, symbol>()
    for (const e of chat) {
      const nonce = e.data.clientNonce
      if (!nonce || e.kind !== 'user' || e.id !== localEntryId(nonce)) continue
      const pending = this.trackPendingSend(nonce, botId)
      if (pending) pendingAtRequest.set(nonce, pending.generation)
    }

    try {
      const older = await stream.client.history(botId, first, HISTORY_PAGE_SIZE)
      if (this.historyStream !== stream || entries !== this.entries || signal?.aborted) return
      // Legacy hosts can serve pages even when the replay has no provable end.
      if (stream.hasCatchUpCount && !stream.caughtUp) return 'replaying'
      for (const e of older) this.upsert(e)
      for (const e of older) {
        const nonce = e.data.clientNonce
        if (!nonce || e.botId !== botId || !Number.isSafeInteger(e.seq) || e.seq <= 0 || e.seq >= first) continue
        const pending = this.pendingSends.get(nonce)
        if (!pending || pending.generation !== pendingAtRequest.get(nonce) || !this.pendingSendFor(e)) continue
        const paged = { stream, entryId: e.id, seq: e.seq }
        if (stream.caughtUp) this.confirmPagedSend(nonce, botId, paged)
        else pending.paged = paged
      }
      if (older.length < HISTORY_PAGE_SIZE) this.historyComplete.add(botId)
      this.changed()
      return older.length > 0 ? 'loaded' : undefined
    } catch (error) {
      console.warn('history failed', error)
    }
  }

  /** Asks the host to look a shown thread's pull request up again: it comes in the bot's `work[].pr` and in the
   * answer, which an older thread (past `work`) shows. Undefined when there is no answer: offline, or a host from
   * before pull requests, which doesn't know the call. */
  async refreshThreadPr(botId: string, threadId: string): Promise<PullRequest | null | undefined> {
    if (this.retired || this.isOffline) return undefined
    const answer = await this.withLink((c) => c.call<{ pr?: unknown }>('refreshThreadPr', { botId, threadId })).catch(() => undefined)
    return answer && normalizePullRequest(answer.pr)
  }

  /** The task's pending card, loading up to `CARD_PAGES` earlier pages to find it. */
  async cardOf(botId: string, taskId: string, signal?: AbortSignal): Promise<Entry | undefined> {
    if (signal?.aborted) return
    const findCard = () => {
      const entries = this.allEntries(botId)
      const id = this.bots.get(botId)?.work.find((task) => task.id === taskId)?.card?.id
      return id ? entries.find((entry) => entry.id === id && !entry.data.removed) : pendingCards(entries).get(taskId)
    }
    const card = findCard()
    const stream = this.historyStream
    if (card || !stream || !this.canLoadOlder(botId)) return card

    const entries = this.entries
    const current = () => this.historyStream === stream && this.entries === entries
    const controller = new AbortController()
    const search = signal ? AbortSignal.any([signal, controller.signal]) : controller.signal
    const stopped = new Promise<undefined>((resolve) => search.addEventListener('abort', () => resolve(undefined), { once: true }))
    let onCaughtUp: (() => void) | undefined
    const unsubscribe = this.subscribe(() => {
      if (!current()) controller.abort()
      else if (stream.caughtUp) onCaughtUp?.()
    })

    try {
      for (let pages = 0; pages < CARD_PAGES && this.canLoadOlder(botId);) {
        const before = oldestLoadedSeq(this.allEntries(botId)) ?? Infinity
        const result = await Promise.race([this.loadHistoryPage(botId, search), stopped])
        if (search.aborted || !current()) return
        const found = findCard()
        if (found || !result) return found
        if (result === 'replaying') {
          if (!stream.caughtUp) {
            const ready = new Promise<void>((resolve) => { onCaughtUp = resolve })
            const timeout = setTimeout(() => controller.abort(), CARD_REPLAY_TIMEOUT)
            try { await Promise.race([ready, stopped]) } finally { clearTimeout(timeout) }
          }
          if (search.aborted || !current()) return
          const replayed = findCard()
          if (replayed) return replayed
          continue
        }
        if ((oldestLoadedSeq(this.allEntries(botId)) ?? Infinity) >= before) return
        pages++
      }
    } finally {
      unsubscribe()
      controller.abort()
    }
  }

  setSelection(id: string | null) {
    this.selection = id
    this.changed()
  }
}

// ponytail: in-memory attachment cache; a disk cache (main process) if relaunches refetching hurts.
const attachmentCache = new Map<string, Uint8Array>()

function recalledFiles(answer: RecallAnswer, previews?: ReadonlyMap<string, Uint8Array>): OutgoingFile[] {
  return (answer.attachments ?? []).map(({ id, name, size }) => ({
    id, name, size, uploaded: true, data: previews?.get(id) ?? new Uint8Array(),
  }))
}

/** Uploads `files` for one message (to the thread of `taskId` when given), each cached as sent; their upload ids. */
async function uploadFiles(client: HostClient, botId: string, files: OutgoingFile[], thread?: ThreadUploadTarget, checkActive?: () => void): Promise<string[]> {
  const ids: string[] = []
  for (const file of files) {
    checkActive?.()
    // A recalled message's file is on the computer already.
    if (file.uploaded) {
      ids.push(file.id)
      continue
    }
    const id = crypto.randomUUID()
    await client.upload(botId, id, file.name, file.data, thread, checkActive)
    cacheAttachment(id, file.data)
    ids.push(id)
  }
  return ids
}

function cacheAttachment(id: string, data: Uint8Array) {
  attachmentCache.set(id, data)
}

export { isWorking, needsYou }

/** One skill or connector an agent keeps for itself (`agentGear`). */
export interface AgentGearItem {
  name: string
  description?: string
  detail?: string
}

/** One MCP server an agent has on a login (`agentMcp`): `account` ones come with the login, `shared` ones from the computer's setup. */
export interface AgentMcpServer {
  name: string
  group: 'account' | 'shared'
  state: 'connected' | 'needsAuth' | 'failed' | 'unchecked' | 'disabled'
  detail: string
  reason?: string
}

export interface AgentMcp {
  supported: boolean
  /** Epoch milliseconds. */
  checkedAt: number
  servers: AgentMcpServer[]
}
