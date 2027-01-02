import type { HostAlert } from '@shared/alerts'
import { checkVersions, isBelow, type VersionMismatch } from '@shared/compat'
import { mixesAgents } from '@shared/fallbacks'
import {
  type AccessRequest,
  type Bot,
  type CloudStatus,
  type Computer,
  type Entry,
  type Hello,
  type PairingRequest,
  type BrowserState,
  type ScreenState,
  type Usage,
  normalizeBot,
  shownEntries,
} from '@shared/models'
import { isAddress, type RemoteBot } from '@shared/groups-across'
import type { Network, NetworkView, RecoveryCode } from '@shared/network'
import { changedToNotice, type AgentSetup } from '@shared/agent-setups'
import { HostError, type HostClient, type HostRoute, type HostTransport } from '../client/host-client'
import type { CloudPlacement } from '../lib/cloud-computer'
import type { RunDetail, WorkflowDetail, WorkflowStep, WorkflowSummary } from '../views/workflows/workflow'
import { readAccessGroups } from '../lib/access-rules'
import { rosterOrder } from '../lib/computer-roster'
import { CloudUpdateWait, HOST_UPDATE_WAIT, hostVersionLine, offerHostUpdate, type HostUpdate, type HostUpdateOffer, type HostVersionLine } from '../lib/host-update'
import { Observable } from '../lib/observable'
import { ComposerDrafts } from '@shared/composer-drafts'
import { DraftFiles, indexedDbShelf } from './draft-files'
import { SidePanels } from './side-panels'
import { analytics } from './analytics'
import { canLoadHistory } from '@shared/mirror-window'
import { wireMaxThreads } from '@shared/work'
import { loadIconCache, saveIconCache } from '../lib/icon-cache'
import { trNow } from '../lib/tr-now.ts'
import { ThreadTranscripts } from './thread-transcripts'
import { OlderThreads, type OlderThread } from './older-threads'
import type { AgentModels } from '@shared/agent-models'

/** A bot of another computer, as the views draw and name any other. The same one for the same member. */
const faces = new WeakMap<RemoteBot, Bot>()
export function asBot(remote: RemoteBot): Bot {
  let bot = faces.get(remote)
  if (!bot) {
    const { id, name, about, avatarColor, avatarShape } = remote
    bot = normalizeBot({ id, name, description: about, avatarColor, avatarShape })
    faces.set(remote, bot)
  }
  return bot
}

/** The first host that goes without a lead on request (`removeLead`). */
const REMOVE_LEAD_HOST = '2.66.0'

export type Connection =
  | { kind: 'unpaired' }
  | { kind: 'connecting' }
  | { kind: 'online' }
  /** `waking`: the relay is starting it (a cloud computer asleep). */
  | { kind: 'computerOffline'; lastSeen: number | null; waking?: boolean }
  | { kind: 'offline'; message: string }
  | { kind: 'unauthorized'; message: string }

/**
 * The state half of `BotStore`: one computer's mirror (bots, transcripts), the selectors views
 * read, entry merging and the on-device cache.
 */
export class BotMirror extends Observable {
  icons: import('@shared/custom-icons').CustomIcons = {}
  private iconsReceived = false
  protected iconsRevision = -1
  iconsEpoch = 0

  applyIcons(icons: import('@shared/custom-icons').CustomIcons, revision = 0) {
    if (revision < this.iconsRevision) return
    this.iconsRevision = revision
    this.iconsReceived = true
    void saveIconCache(this.cacheKey, icons).catch((error: unknown) => console.warn('Could not cache custom icons', error))
    this.restoreIcons(icons)
  }

  private restoreIcons(icons: import('@shared/custom-icons').CustomIcons) {
    this.icons = icons
    for (const [id, bot] of this.bots) this.bots.set(id, this.withIcon(bot))
    this.onRosterChanged?.()
    this.changed()
  }

  /** Icons sync apart from bots, so no bot the host sends carries its custom icon. */
  private withIcon(bot: Bot): Bot {
    return { ...bot, customIcon: this.icons[`bot:${bot.id}`] }
  }

  /** Stores a bot the host sent, with its custom icon. */
  protected putHostBot(bot: Bot): Bot {
    // What was said meanwhile is read again once its computer answers (`readGroup`).
    if (bot.ownedBy && bot.ownedBy.reach !== 'here') this.toRead.add(bot.id)
    this.olderThreads.keep(bot.id, this.bots.get(bot.id)?.work, bot.work)
    const stored = this.withIcon(bot)
    this.bots.set(stored.id, stored)
    return stored
  }
  computer: Computer
  connection: Connection = { kind: 'connecting' }
  hostRoute: HostRoute | null = null
  /** Set for a Codync Cloud computer: who runs it, where, and whether it's awake (the account's computer list). */
  cloudHosting: CloudPlacement | null = null
  client: HostClient | null = null
  hello: Hello | null = null
  hostVersion: { version: string; minApp?: string | null } | null = null
  /** An update asked of this computer from here while it's behind; cleared once its version changes. */
  hostUpdate: HostUpdate | null = null
  bots = new Map<string, Bot>()
  entries = new Map<string, Entry[]>()
  private threadTranscripts = new ThreadTranscripts()
  /** Ended threads from before the last day, listed on the Threads page (`hello.threadKeepDays` hosts). */
  readonly olderThreads = new OlderThreads(() => this.changed())
  /** *Show bot threads' status* as the mirror last saved it: what the Threads list goes by until a hello comes. */
  private cachedBotThreadStatus: boolean | undefined
  usage: Usage = { providers: [] }
  /** The agents' model lists this computer gave, by agent and login profile: a model picker opens on one at once. */
  private readonly modelLists = new Map<string, AgentModels>()
  screen: ScreenState | null = null
  accessRequests: AccessRequest[] = []
  pairingRequests: PairingRequest[] = []
  cloud: CloudStatus | null = null
  /** This computer's network; null until known, and on hosts without `networkView`. */
  network: NetworkView | null = null
  /** Its networks as it listed itself when it was last heard, for what its bots are called there while it is away. */
  private keptNetworks: Network[] | null = null
  /** The computer's installs, running on their own or just ended (`agentSetups`). */
  agentSetups: AgentSetup[] = []
  /** The host keeps an install running with no app watching (`agentSetups` in its stream's hello); an older one ends
   *  it when its terminal closes. */
  runsSetups = false
  /** Installs that ended or ask something since the user last looked: Extensions shows each until it is opened or put away. */
  setupNotices: AgentSetup[] = []
  /** A new network's recovery code until the user says they saved it: the host keeps it nowhere. */
  recoveryCode: RecoveryCode | null = null
  historyComplete = new Set<string>()
  /** The groups of other computers whose newest messages this app may not have: `readGroup` asks for them. */
  protected readonly toRead = new Set<string>()
  readonly composerDrafts: ComposerDrafts
  /** The files of each draft, kept with it as its text is. */
  readonly draftFiles: DraftFiles
  readonly sidePanels = new SidePanels()
  lastError: string | null = null
  /** Set when `lastError` must not open the generic failure dialog. */
  quietError = false
  workflows: WorkflowSummary[] = []
  workflowMethodMissing = false
  workflowSession: { id: string; dirty: boolean; runId: string | null; followLive: boolean } | null = null
  workflowDetail: WorkflowDetail | null = null
  workflowDetailToken = 0
  workflowRunToken = 0
  workflowRun: RunDetail | null = null
  /** The latest state of a step run on its own ("Run this step"): it belongs to no run, so `workflowRun` never carries it. */
  workflowSoloStep: WorkflowStep | null = null
  /** The host predates `workflowStep`: a solo step's event can't be read back, while every other workflow method works. */
  workflowStepMissing = false
  workflowDeleted: string | null = null
  /** A kit view selected a bot on this store (new bot or group, editor); the account picks it up. */
  selection: string | null = null
  /** Permission cards whose answer is on its way, with the chosen option. */
  answering = new Map<string, string>()
  /** The last message brought back to a box: its draft key, and when (the box's outline flashes). */
  lastRecall: { draftKey: string; at: number; text: string; via: 'button' | 'key' } | null = null

  onRosterChanged: (() => void) | null = null
  /** The host's alerts for bots no chat on screen shows (a system notification, if the user turned those on). */
  onAlert: ((alert: HostAlert) => void) | null = null
  onComputerChanged: ((c: Computer) => void) | null = null

  protected waiting = 0
  protected rev = 0
  /** While everything is fetched again (`refetchAll`): the entries the computer has sent since it began. */
  protected refetched: Set<string> | null = null
  protected hostId: string | null = null
  protected retired = false
  protected unreadable = false
  /** The computer turned the channel's handshake down for a version (`refusalMismatch`), until a `hello` gets through. */
  protected versionRefused: VersionMismatch | null = null
  protected saveTimer: ReturnType<typeof setTimeout> | null = null
  /** This cloud computer has been behind this app for longer than its update takes (`cloudUpdateWait`). */
  protected cloudUpdateStalled = false
  protected readonly cloudUpdateWait = new CloudUpdateWait((stalled) => {
    if (stalled === this.cloudUpdateStalled) return
    this.cloudUpdateStalled = stalled
    if (stalled) analytics.track({ event: 'cloud_update_stalled' })
    this.changed()
  })
  /** What the mirror was synced under (`syncStamp`): from the cache, then from each hello. Null: nothing held yet. */
  protected cacheStamp: string | null = null

  constructor(
    computer: Computer,
    readonly isLoopback: boolean,
    protected makeTransport: () => HostTransport,
    protected appVersion = window.codync.appVersion,
    readonly contextId = 'local',
  ) {
    super()
    this.computer = computer
    this.composerDrafts = new ComposerDrafts(localStorage, `codync-drafts-v1-${JSON.stringify([contextId, computer.id])}`,
      () => this.setError(trNow("Couldn't save the draft on this device. Your text is still here; keep this window open until you send or copy it.")))
    this.draftFiles = new DraftFiles(indexedDbShelf(JSON.stringify([contextId, computer.id])),
      (files) => analytics.track({ event: 'draft_files_restore_failed', files }),
      () => this.setError(trNow("Couldn't keep the draft's files on this device. They're still here; keep this window open until you send them.")))
    this.loadCache()
    this.subscribe(() => this.cloudUpdateWait.note(this.cloudUpdateWaitRuns))
  }

  // MARK: drafts (text and files together)

  /** What this device keeps of a deleted bot's conversations: the drafts of its chat, artifacts and threads, and how their side panels were left. */
  protected forgetConversations(botId: string) {
    this.sidePanels.removeBot(botId)
    this.composerDrafts.removeBot(botId)
    this.draftFiles.removeBot(botId)
  }

  protected clearDrafts() {
    this.composerDrafts.clear()
    this.draftFiles.clear()
  }

  protected retireDrafts() {
    this.composerDrafts.retire()
    this.draftFiles.retire()
  }

  // MARK: derived

  get isOffline() {
    const k = this.connection.kind
    return k === 'computerOffline' || k === 'offline' || k === 'unauthorized'
  }

  /** Loopback has no relay mailbox. */
  get canQueue() {
    return false
  }

  /** What headers show: a reconnect the grace period keeps quiet reads "Connecting…" while an action waits. */
  get shownConnection(): Connection {
    return this.waiting > 0 && this.connection.kind === 'online' ? { kind: 'connecting' } : this.connection
  }

  get hostName() {
    return this.hello?.name ?? this.computer.name
  }

  /** How far the browser of this computer's bots is, from its `browser` event. */
  showBrowser(browser: BrowserState) {
    if (!this.hello) return
    this.hello = { ...this.hello, browser }
    this.changed()
  }

  /** The automatic bot order switch as the computer has it: switched here, or its `autoOrder` event (another device). */
  showAutoOrder(on: boolean) {
    if (!this.hello || this.hello.autoOrder === on) return
    this.hello = { ...this.hello, autoOrder: on }
    this.changed()
  }

  /** *Show bot threads' status* as this computer keeps it for the account; undefined before hello or on older hosts. */
  get botThreadStatus() {
    return this.hello?.botThreadStatus
  }

  /** Whether this computer's bot-started threads show their status marks: its switch, always on an older host, which
   * has none and hides nothing; before its hello, as the mirror last saved it, so the Threads list opens in its last
   * order; else hidden. */
  get showsBotThreadStatus() {
    return this.knownBotThreadStatus ?? false
  }

  /** *Show bot threads' status* as far as known (see `showsBotThreadStatus`); undefined while neither the hello nor the
   *  mirror's copy says, which the cache keeps. */
  private get knownBotThreadStatus() {
    return this.hello ? (this.hello.botThreadStatus ?? true) : this.cachedBotThreadStatus
  }

  /** *Show bot threads' status* as the computer has it: switched here, or its `botThreadStatus` event (another device). */
  showBotThreadStatus(on: boolean) {
    if (!this.hello || this.hello.botThreadStatus === on) return
    this.hello = { ...this.hello, botThreadStatus: on }
    this.changed()
  }

  /** *Resend when the limit resets* as this computer has it; undefined before hello or on older hosts. */
  get autoResend() {
    return this.hello?.autoResend
  }

  /** *Resend when the limit resets* as the computer has it: switched here, or its `autoResend` event (another device). */
  showAutoResend(on: boolean) {
    if (!this.hello || this.hello.autoResend === on) return
    this.hello = { ...this.hello, autoResend: on }
    this.changed()
  }

  /** When old threads are deleted as the computer has it: chosen here, or its `threadKeepDays` event (another device). */
  showThreadKeepDays(days: number) {
    if (!this.hello || this.hello.threadKeepDays === days) return
    this.hello = { ...this.hello, threadKeepDays: days }
    // The computer deletes what the new choice no longer keeps: list them again.
    this.olderThreads.reset(true)
    this.changed()
  }

  /** `backend`'s model list for `loginProfile` (null: the default login) as this computer gave it last. */
  modelsFor(backend: string, loginProfile: string | null): AgentModels | null {
    return this.modelLists.get(`${backend}/${loginProfile ?? ''}`) ?? null
  }

  keepModels(backend: string, loginProfile: string | null, list: AgentModels) {
    this.modelLists.set(`${backend}/${loginProfile ?? ''}`, list)
    this.changed()
  }

  /** A new name for this computer: its host's `name` event, or a cloud computer renamed from here (shown before its host,
   * asleep perhaps, says so). */
  setHostName(name: string) {
    if (!this.hello || this.hello.name === name) return
    this.hello = { ...this.hello, name }
    this.changed()
  }

  setCloudHosting(hosting: CloudPlacement | null) {
    if (JSON.stringify(hosting) === JSON.stringify(this.cloudHosting)) return
    this.cloudHosting = hosting
    this.changed()
  }

  /** A Codync Cloud computer that's asleep, or on its way up: a connection or a message wakes it, so it isn't offline. */
  get isAsleep() {
    return this.connection.kind === 'computerOffline' && (this.isWaking || this.cloudHosting?.state === 'stopped' || this.cloudHosting?.state === 'stopping')
  }

  /** Can't be reached, and not because it's updating or asleep (or waking), which come back on their own (iOS `BotStore.isUnreachable`). */
  get isUnreachable() {
    return this.isOffline && !this.isUpdating && !this.isAsleep
  }

  /** The relay is waking this cloud computer (about 10 to 30 seconds): it's coming, not offline. Only the relay says so:
   * the account list's `starting` stays after a wake whose host never came back. */
  get isWaking() {
    return this.connection.kind === 'computerOffline' && this.connection.waking === true
  }

  /** A Codync Cloud computer older than this app's `minHost`: the cloud updates it on its own (this app's `Codync-App` header asks for it). */
  get awaitsCloudUpdate() {
    return this.mismatch?.kind === 'updateHost' && this.cloudHosting !== null
  }

  /** The wait for a cloud update runs (`cloudUpdateWait`): behind this app, and the link isn't on its way back (a computer
   *  that restarts to update drops it, and one asleep isn't updating), so time spent reconnecting never counts. */
  get cloudUpdateWaitRuns() {
    const link = this.connection.kind
    return this.awaitsCloudUpdate && link !== 'connecting' && link !== 'computerOffline'
  }

  /** The cloud is moving this computer to the host this app needs, and that hasn't taken longer than it should. */
  get isCloudUpdating() {
    return this.awaitsCloudUpdate && !this.cloudUpdateStalled
  }

  /** The cloud's update of this computer never landed: the card says so instead of spinning for good. */
  get isCloudUpdateStalled() {
    return this.awaitsCloudUpdate && this.cloudUpdateStalled
  }

  get mismatch(): VersionMismatch | null {
    if (this.versionRefused) return this.versionRefused
    if (!this.hostVersion) return null
    const found = checkVersions(this.appVersion, this.hostVersion.version, this.hostVersion.minApp)
    if (found) return found
    if (this.unreadable && isBelow(this.appVersion, this.hostVersion.version)) return { kind: 'updateApp', minimum: this.hostVersion.version }
    return null
  }

  /**
   * The host answered and this app works with it (no version mismatch): controls that call the host appear only then,
   * so nothing shows before `hello` or on a host below `MIN_HOST` that would fail.
   */
  get hostSupported() {
    return this.hostVersion !== null && this.mismatch === null
  }

  /** Roster sections: the menus offer them once the host answered. */
  get hasRosterSections() {
    return this.hostSupported
  }

  /** The user picks the lead (`setLead`) and may delete it, once the host answered. */
  get hasLeadChoice() {
    return this.hostSupported
  }

  /** The user may take the role from the lead (`removeLead`), on a host that knows how. */
  get canRemoveLead() {
    return this.hostSupported && !isBelow(this.hostVersion?.version ?? '', REMOVE_LEAD_HOST)
  }

  /** The user names this computer here, on a host that takes it: a cloud computer is named in Codync Cloud. */
  get canRename() {
    return this.connection.kind === 'online' && this.hello?.device !== 'cloud'
      && this.hostSupported
  }

  /** What the update notice offers while this computer is behind this app. */
  get hostUpdateOffer(): HostUpdateOffer {
    return offerHostUpdate(this.hostUpdate, this.hello?.canUpdate === true)
  }

  /** This computer's Codync row at `now` (Settings > Computers); null until its `hello` arrives. */
  hostVersionLine(now = Date.now()): HostVersionLine | null {
    if (!this.hello) return null
    return hostVersionLine(this.hello.version, this.hello.latestVersion, this.mismatch,
      offerHostUpdate(this.hostUpdate, this.hello.canUpdate === true, now), this.hostName, this.hello.os, this.cloudHosting !== null,
      this.hello.keepsWork === true)
  }

  /** Out of reach while an update asked from here installs: the computer restarts on its own, so it
   *  reads as updating, not as a lost connection (kit's `BotStore.isUpdating`). */
  get isUpdating(): boolean {
    return this.connection.kind !== 'online' && this.hostUpdateOffer.kind === 'updating'
  }

  /** When an update asked from here stops reading as under way; null when none was asked. */
  get hostUpdateWaitEnds(): number | null {
    return this.hostUpdate?.kind === 'requested' ? this.hostUpdate.at + HOST_UPDATE_WAIT : null
  }

  /** Roster order: the lead, then pinned bots, then where the user dragged them, then most recent activity. */
  get roster(): Bot[] {
    return [...this.bots.values()].filter((b) => !b.hidden && !b.conversation).sort(rosterOrder)
  }

  /** Conversations between two bots: in no list, but what waits for the user in one still counts. */
  get conversations(): Bot[] {
    return [...this.bots.values()].filter((b) => b.conversation)
  }

  /** The visible bots run more than one agent, so the roster marks each with its agent's logo. Not before
   * `hello`: it names the logos, and without it every badge would be the same generic one. */
  get mixesAgents(): boolean {
    return this.hello !== null && mixesAgents([...this.bots.values()].filter((b) => !b.hidden))
  }

  /** The bots hidden from the list, never the plain box; unsorted: `hiddenSection` orders them. */
  get hiddenBots(): Bot[] {
    return [...this.bots.values()].filter((b) => b.hidden && !b.plain && !b.conversation)
  }

  /** The computer's box for threads without a bot, once the first one started. */
  get plainBox(): Bot | undefined {
    return [...this.bots.values()].find((b) => b.plain)
  }

  backendName(id: string) {
    return this.hello?.backends.find((b) => b.id === id)?.name ?? builtInBackendName(id)
  }

  /** The ACP registry id an agent's logo is under (`AgentIcon`). */
  agentRegistry(id: string) {
    return this.hello?.backends.find((b) => b.id === id)?.registry ?? id
  }

  /** A bot's or group's chat, trace entries included. */
  allEntries(botId: string) {
    const list = this.entries.get(botId)
    return list ? shownEntries(list) : []
  }

  /** Not while everything is fetched again (`refetchAll`): a page would sit below entries about to go. */
  canLoadOlder(botId: string) {
    return !this.refetched && canLoadHistory(this.allEntries(botId), this.historyComplete.has(botId))
  }

  /** The bots of this computer that `ids` name. */
  botsHere(ids: string[]): Bot[] {
    return ids.map((id) => this.bots.get(id)).filter((b): b is Bot => !!b)
  }

  /** The bots that take part in `group`, those of other computers last. */
  members(group: Bot): Bot[] {
    return [...this.botsHere(group.members), ...group.remoteMembers.filter((m) => m.state === 'allowed').map(asBot)]
  }

  /** The bot `id` names: one here, or one of another computer in a group. */
  side(id: string | null | undefined): Bot | undefined {
    if (!id) return undefined
    const here = this.bots.get(id)
    if (here || !isAddress(id)) return here
    for (const bot of this.bots.values()) {
      const member = bot.remoteMembers.find((m) => m.id === id)
      if (member) return asBot(member)
    }
    return undefined
  }

  /** A bot's name; `fallback` for one that isn't this computer's (a bot on another computer). */
  authorName(id: string | null | undefined, fallback?: string) {
    if (!id) return fallback || trNow('A deleted bot')
    // A conversation's other side may be on another computer: the conversation carries its name.
    // One of another computer that left the group goes by its address.
    return this.side(id)?.name || fallback || this.conversations.find((c) => c.conversation!.peer?.id === id)?.conversation!.peer!.name || (isAddress(id) ? id : trNow('A deleted bot'))
  }

  get connectionLabel() {
    if (this.isWaking) return 'Waking the computer…'
    if (this.isAsleep) return 'Sleeping'
    switch (this.shownConnection.kind) {
      case 'online':
        return this.isCloudUpdating ? 'Updating…' : this.mismatch ? 'Needs update' : 'Connected'
      case 'connecting':
        return 'Connecting…'
      case 'computerOffline':
      case 'offline':
        return 'Offline'
      case 'unauthorized':
        return 'No access'
      case 'unpaired':
        return 'Not paired'
    }
  }

  updateComputer(change: (c: Computer) => Computer) {
    const next = change({ ...this.computer })
    if (JSON.stringify(next) === JSON.stringify(this.computer)) return
    this.computer = next
    this.onComputerChanged?.(next)
    this.changed()
  }

  protected upsert(e: Entry) {
    this.refetched?.add(e.id)
    const list = [...(this.entries.get(e.botId) ?? [])]
    const i = list.findIndex((x) => x.id === e.id)
    if (i >= 0) {
      // A late API response mustn't undo a newer SSE update.
      if (e.rev < list[i]!.rev) return
      list[i] = e
    } else {
      // Replace the optimistic copy of a message we sent.
      const nonce = e.kind === 'user' ? e.data.clientNonce : undefined
      const filtered = nonce ? list.filter((x) => x.id !== `local-${nonce}`) : list
      const last = filtered[filtered.length - 1]
      if (last && last.seq > e.seq && e.seq > 0) {
        const at = filtered.findIndex((x) => x.seq > e.seq)
        filtered.splice(at < 0 ? filtered.length : at, 0, e)
      } else {
        filtered.push(e)
      }
      this.entries.set(e.botId, filtered)
      return
    }
    this.entries.set(e.botId, list)
  }

  /** Holds a thread's transcript from now until the returned function is called: its details are open. */
  watchThread(threadId: string): () => void {
    return this.threadTranscripts.watch(threadId)
  }

  /** A watched thread's transcript, oldest first. */
  threadEntriesOf(threadId: string): Entry[] {
    return this.threadTranscripts.of(threadId)
  }

  /** More of a thread's transcript (fetched, or a live `threadEntry`). */
  protected mergeThread(threadId: string, entries: Entry[]) {
    this.threadTranscripts.merge(threadId, entries)
  }

  setError(message: string | null) {
    this.quietError = false
    this.lastError = message
    this.changed()
  }

  /** The open workflow. Dirty flips do not re-render the rest of the window. */
  setWorkflowSession(session: { id: string; dirty: boolean; runId: string | null; followLive: boolean } | null) {
    const idChanged = this.workflowSession?.id !== session?.id
    this.workflowSession = session
    if (idChanged) this.changed()
  }

  upsertWorkflow(workflow: WorkflowSummary) {
    const summary = { id: workflow.id, title: workflow.title, revision: workflow.revision, enabled: workflow.enabled, updatedAt: workflow.updatedAt, running: workflow.running, lastRun: workflow.lastRun, location: workflow.location }
    this.workflows = [summary, ...this.workflows.filter((item) => item.id !== workflow.id)].sort((a, b) => b.updatedAt - a.updatedAt)
    this.changed()
  }

  removeWorkflow(id: string) {
    this.workflows = this.workflows.filter((item) => item.id !== id)
    this.changed()
  }

  clearWorkflowDeleted() {
    this.workflowDeleted = null
  }

  /** The detail the open canvas already applied. Does not count as a remote graph change. */
  rememberWorkflowDetail(workflow: WorkflowDetail) {
    this.workflowDetail = workflow
    this.changed()
  }

  /** A host without the workflow methods hides the entry and keeps the sentence off the generic dialog. */
  reportWorkflowFailure(error: unknown) {
    if (!(error instanceof HostError) || error.message !== 'unknown method') {
      console.error('workflow', error)
      return false
    }
    this.workflowMethodMissing = true
    this.quietError = true
    this.lastError = error.message
    this.workflows = []
    this.changed()
    return true
  }

  protected resetWorkflowMirror() {
    this.workflows = []
    this.workflowMethodMissing = false
    this.workflowSession = null
    this.workflowDetail = null
    this.workflowRun = null
    this.workflowSoloStep = null
    this.workflowStepMissing = false
    this.workflowDeleted = null
    if (this.quietError) {
      this.quietError = false
      this.lastError = null
    }
  }

  /** Where the installs stand now; answers whether one of them just finished, so the agent list is read again. */
  protected applyAgentSetups(next: AgentSetup[]): boolean {
    const noticed = changedToNotice(this.agentSetups, next)
    const kept = this.setupNotices.filter((n) => next.some((s) => s.term === n.term && s.state === n.state))
    this.setupNotices = [...kept.filter((n) => !noticed.some((s) => s.term === n.term)), ...noticed]
    this.agentSetups = next
    this.changed()
    return noticed.some((s) => s.state === 'done' || s.state === 'failed')
  }

  /** The installs as a new stream finds them: no news, and a notice whose run moved on while away goes. */
  protected resyncAgentSetups(next: AgentSetup[]) {
    this.setupNotices = this.setupNotices.filter((n) => next.some((s) => s.term === n.term && s.state === n.state))
    this.agentSetups = next
  }

  /** An install ended: what is on the computer changed. */
  protected setupFinished() {}

  /** The user saw how install `term` went (opened it, or put the notice away). */
  dismissSetupNotice(term: string) {
    this.setupNotices = this.setupNotices.filter((n) => n.term !== term)
    this.changed()
  }

  /** The view as the host sends it, its access rules read once here (`readAccessGroups`). */
  setNetwork(network: NetworkView | null) {
    this.network = network?.accessRules === undefined ? network : { ...network, accessRules: readAccessGroups(network.accessRules) }
    this.changed()
  }

  /** The networks this computer is in, as it last said; null where it never did. */
  get knownNetworks(): Network[] | null {
    return this.network?.networks ?? this.keptNetworks
  }

  setRecoveryCode(code: RecoveryCode | null) {
    this.recoveryCode = code
    this.changed()
  }

  // MARK: cache (instant launch, offline reading)

  private get cacheKey() {
    return `codync-mirror-${this.contextId}-${this.computer.id}`
  }

  private loadCache() {
    void loadIconCache(this.cacheKey).then((icons) => {
      if (!this.retired && !this.iconsReceived) this.restoreIcons(icons)
    }).catch((error: unknown) => console.warn('Could not read cached icons', error))
    try {
      const raw = localStorage.getItem(this.cacheKey)
      if (!raw) return
      const cache = JSON.parse(raw) as {
        stamp?: string; hostId?: string; rev: number; bots: Bot[]; entries: Entry[]; botThreadStatus?: boolean; olderThreads?: OlderThread[]; networks?: Network[]
      }
      this.cacheStamp = cache.stamp ?? ''
      this.hostId = cache.hostId ?? null
      this.rev = cache.rev
      // A copy cached by an older app lacks the fields added since.
      this.bots = new Map(cache.bots.map((b) => [b.id, normalizeBot(b)]))
      const grouped = new Map<string, Entry[]>()
      for (const e of cache.entries) grouped.set(e.botId, [...(grouped.get(e.botId) ?? []), e])
      this.entries = grouped
      this.cachedBotThreadStatus = cache.botThreadStatus
      this.keptNetworks = cache.networks ?? null
      // As saved, as the cached bots are: already read once, so nothing (`startedBy`) is lost to a second reading.
      this.olderThreads.restore((cache.olderThreads ?? []).filter((t) => typeof t?.botId === 'string' && typeof t.id === 'string'))
    } catch (error) {
      console.warn('bot cache: unreadable, starting from the host', error)
    }
  }

  protected scheduleSave() {
    if (this.retired) return
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.saveTimer = setTimeout(() => this.saveCache(), 2000)
  }

  saveCache() {
    if (this.retired) return
    // Keep the newest 200 entries per bot; older ones page in from the host.
    const kept: Entry[] = []
    for (const [id, list] of this.entries) {
      // Another computer's group stays there: only what this device has yet to send is its own.
      if (!this.bots.get(id)?.ownedBy) kept.push(...list.filter((e) => !e.id.startsWith('local-')).slice(-200))
      kept.push(...list.filter((e) => e.id.startsWith('local-') && e.data.status === 'failed'))
    }
    // In the host's shape, since loading reads the cache as the host's bots.
    const bots = [...this.bots.values()].map(({ customIcon: _image, ...bot }) => ({ ...bot, maxThreads: wireMaxThreads(bot.maxThreads), ...(bot.ownedBy ? { lastMessage: null } : {}) }))
    // Saved partway through a refetch, the cache says so: the next launch begins it again.
    const stamp = this.refetched ? '' : this.cacheStamp ?? ''
    const cache = {
      stamp, hostId: this.hostId, rev: this.rev, bots, entries: kept,
      // The Threads list as it last read, so the next launch opens it in this order before the hello comes.
      botThreadStatus: this.knownBotThreadStatus, olderThreads: this.olderThreads.shown,
      // With its own row alone.
      networks: this.knownNetworks?.map((network) => ({ ...network, computers: network.computers.filter((computer) => computer.me), rules: [] })),
    }
    try {
      localStorage.setItem(this.cacheKey, JSON.stringify(cache))
    } catch (error) {
      console.warn('bot cache: could not save', error)
    }
  }
}

export function builtInBackendName(id: string) {
  switch (id) {
    case 'claude':
      return 'Claude Code'
    case 'codex':
      return 'Codex'
    case 'opencode':
      return 'OpenCode'
    case 'grok':
      return 'Grok Build'
    case 'gemini':
      return 'Gemini CLI'
    default:
      return trNow('Custom agent')
  }
}
