import { isChat, unseen, type AccessRequest, type CloudStatus, type Entry, type Hello, type PairingRequest } from '@shared/models'
import { isUndelivered, type GroupReach } from '@shared/groups-across'
import { isOutsideLoadedWindow, snapshotFloors } from '@shared/mirror-window'
import { clearsOnOpen } from '@shared/dot'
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
const MISMATCH_RECHECK = 30_000
/** The mismatch recheck while an update asked from here runs, so the notice leaves soon after. */
const UPDATE_RECHECK = 5_000
/** Raise when the app starts to need a field the rows it cached may lack (4: the work rows' `origin` and `dot`;
 *  5: a plan's `hold`, whose `sandbox` older apps left out of their copy; 6: a group's `remoteMembers`). */
const MIRROR_FORMAT = 6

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

/**
 * The link half of `BotStore`: the events stream (catch-up since `rev`, then live), connection
 * graces, waiting for the link before an action, and read acknowledgements.
 */
export class BotSync extends BotMirror {
  readonly artifacts = new Artifacts(() => this.changed())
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
  private paused = false
  private rewound = false
  /** `window_fell_behind` went out. */
  private fellBehind = false
  private readonly fellBehindWatch = new FellBehindWatch()
  /** The `since` the current events connection asked for, and the per-bot floors snapshotted at its `hello`. */
  private requestedSince = 0
  private floors = new Map<string, number>()
  private readingViews = new Map<string, string>()

  // MARK: lifecycle

  retire() {
    this.retired = true
    this.retireDrafts()
    this.stopTransport()
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.cloudUpdateWait.stop()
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
    this.closeEvents?.()
    this.closeEvents = null
    this.closePresence?.()
    this.closePresence = null
    if (this.dropTimer) clearTimeout(this.dropTimer)
    this.dropTimer = null
    this.heldDrop = null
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
        // Read independent snapshots together, but apply them only after hello and before live events.
        const hello = this.refreshHello(client, loop)
        const snapshots = this.isLoopback ? Promise.allSettled([
          client.call<{ requests: AccessRequest[] }>('accessRequests'),
          client.call<{ requests: PairingRequest[] }>('pairingRequests'),
          client.call<CloudStatus>('cloudStatus'),
        ]) : null
        await hello
        if (!alive()) return
        if (this.mismatch) return void await recheck()
        if (snapshots) {
          const [access, pairing, cloud] = await snapshots
          if (!alive()) return
          if (access.status === 'fulfilled') this.accessRequests = access.value.requests
          else console.warn('accessRequests failed', access.reason)
          if (pairing.status === 'fulfilled') this.pairingRequests = pairing.value.requests
          else console.warn('pairingRequests failed', pairing.reason)
          if (cloud.status === 'fulfilled') this.cloud = cloud.value
          else console.warn('cloudStatus failed', cloud.reason)
          this.changed()
        }
        if (!alive()) return
        await new Promise<void>((resolve, reject) => {
          // A refetch the link cut short starts over: only one whole catch-up says what the computer still has.
          if (this.refetched) this.refetchAll()
          this.requestedSince = this.rev
          this.floors = new Map()
          let catchUpLeft = 0
          this.fellBehindWatch.startCatchUp()
          this.closeEvents = client.events(
            this.requestedSince,
            'desktop',
            (event, stamp) => {
              if (!alive()) return
              this.noteFellBehind(this.fellBehindWatch.take(stamp))
              this.setConnection({ kind: 'online' })
              backoff = 1000
              this.apply(event)
              this.finishRefresh?.()
              // An event that restarted the stream leaves the refetch to the new one.
              if (!alive()) return
              // A host before 2.32.0 doesn't say how long its catch-up is: the held entries go first.
              if (event.type === 'hello') catchUpLeft = event.catchUp ?? 0
              else if (catchUpLeft > 0) catchUpLeft--
              else return
              if (catchUpLeft > 0) return
              this.fellBehindWatch.endCatchUp()
              this.finishRefetch()
              // More may have been said in another computer's group than its catch-up holds.
              for (const bot of this.bots.values()) if (bot.ownedBy) this.toRead.add(bot.id)
              this.changed()
            },
            (error) => (error ? reject(error) : resolve()),
          )
        })
      } catch (error) {
        if (!alive()) return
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
    this.closeEvents?.()
    this.runEvents(this.client)
  }

  private async refreshHello(client: HostClient, loop: number) {
    const epoch = ++this.iconsEpoch
    const h = await client.hello()
    if (this.retired || loop !== this.eventsLoop || epoch !== this.iconsEpoch) return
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

  private apply(event: HostEvent) {
    switch (event.type) {
      case 'icons':
        this.applyIcons(event.icons, event.iconsRevision)
        break
      case 'hello': {
        const otherHost = !!this.hostId && this.hostId !== event.hostId
        const hostRewound = !otherHost && event.rev < this.rev
        if (otherHost) this.resetMirror()
        this.hostId = event.hostId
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
        // A stream asked from the old cursor brings nothing below it: what the mirror let go of (the bots,
        // above all) comes back only from one at rev 0 (#1391).
        if ((otherHost || hostRewound) && this.requestedSince > 0) this.restartEvents()
        break
      }
      case 'bot':
        this.putHostBot(event.bot)
        this.bump(event.bot.rev)
        this.onRosterChanged?.()
        if (unseen(event.bot) > 0) this.acknowledgeVisible(event.bot.id)
        // A thread on screen whose row says something new (never amber: answering is what clears that).
        for (const task of event.bot.work) if (task.thread && clearsOnOpen(task.dot)) this.acknowledgeVisible(task.thread)
        break
      case 'botDeleted':
        this.forgetConversations(event.id)
        this.bots.delete(event.id)
        this.entries.delete(event.id)
        this.floors.delete(event.id)
        this.bump(event.rev)
        if (this.selection === event.id) this.selection = null
        this.onRosterChanged?.()
        break
      case 'entry':
        // Old entries re-stamped by the host (new rev) belong to history paging, not the live window.
        if (!this.isBelowFloor(event.entry)) this.upsert(event.entry)
        this.bump(event.entry.rev)
        this.acknowledgeVisible(event.entry.botId, event.entry)
        break
      case 'threadEntry':
        this.mergeThread(event.thread, [event.entry])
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
        this.artifacts.upsert(event.artifact)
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
      case 'browser':
        this.showBrowser(event.browser)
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
        this.olderThreads.reset(true)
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
  }

  private resetMirror() {
    this.iconsRevision = -1
    this.applyIcons({})
    this.clearDrafts()
    this.bots = new Map()
    this.entries = keptEntries(this.entries, (e) => e.id.startsWith('local-'))
    this.selection = null
    this.onRosterChanged?.()
    this.rev = 0
    this.hostId = null
    this.historyComplete = new Set()
    this.floors = new Map()
    this.screen = null
    this.refetched = null
    this.olderThreads.forget()
    this.saveCache()
  }

  /** Fetches everything again from rev 0, underneath what's shown: the chats keep their entries until the catch-up has all arrived (`finishRefetch`). */
  private refetchAll() {
    this.rev = 0
    this.refetched = new Set()
    this.historyComplete = new Set()
    this.resetWorkflowMirror()
  }

  /** Reconnects have no live-workflow replay: refresh the summary plus the open detail and run. */
  private async reloadWorkflowMirror() {
    await this.loadWorkflowSummaries()
    const session = this.workflowSession
    if (!session) return
    if (!session.dirty && !session.id.startsWith('claude:')) void this.pullWorkflowDetail(session.id)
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
   * Fetches everything again from rev 0. That catch-up brings only each chat's newest entries, so the
   * main-chat ones held now go too: an older one kept would hide the gap from `loadOlder`, which pages
   * from the oldest one held. Messages still sending stay.
   */
  /**
   * The catch-up from rev 0 brought only each chat's newest entries and never says one is gone, so the held
   * ones it didn't bring go: an older one kept would hide the gap from `loadOlder`, which pages from the
   * oldest one held. Messages still sending stay.
   */
  private finishRefetch() {
    const kept = this.refetched
    if (!kept) return
    this.refetched = null
    this.entries = keptEntries(this.entries, (e) => e.id.startsWith('local-') || kept.has(e.id))
  }

  /** How the group `botId`, which another computer has, stands, where its newest messages are to be read for that now
   * (`readGroup`); null: not now. */
  reachToRead(botId: string): GroupReach | null {
    const reach = this.live && this.toRead.has(botId) ? this.bots.get(botId)?.ownedBy?.reach : null
    return reach && reach !== 'connecting' ? reach : null
  }

  /** Reads them: this app keeps none, so it asks after each catch-up and once that computer is back. One that failed waits
   * for the next of those. While it can't be read, what waits for it, or what it refused, is all there is, and the rest is
   * read once it is back. */
  async readGroup(botId: string) {
    const reach = this.reachToRead(botId)
    if (!this.live || !reach) return
    const asked = this.rev
    try {
      const page = await this.live.history(botId, Number.MAX_SAFE_INTEGER, 100)
      if (reach !== this.bots.get(botId)?.ownedBy?.reach) return
      if (reach !== 'here') {
        for (const e of page) this.upsert(e)
        return this.changed()
      }
      this.toRead.delete(botId)
      // Taken in while it was asked, or not there yet.
      const kept = (this.entries.get(botId) ?? []).filter((e) => e.rev > asked || e.id.startsWith('local-') || isUndelivered(e))
      this.entries.set(botId, kept)
      if (page.length < 100) this.historyComplete.add(botId)
      else this.historyComplete.delete(botId)
      for (const e of page) this.upsert(e)
      this.changed()
    } catch (error) {
      console.warn('group history failed', error)
    }
  }

  private isBelowFloor(e: Entry) {
    const held = !!this.entries.get(e.botId)?.some((x) => x.id === e.id)
    return isOutsideLoadedWindow(this.floors.get(e.botId), held, e)
  }

  private bump(r: number) {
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
