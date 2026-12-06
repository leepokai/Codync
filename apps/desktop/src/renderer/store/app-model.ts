import { trackBody } from '@shared/analytics'
import type { HostSnapshot, LocalHost } from '@shared/ipc'
import type { AccessRequest, Bot, Computer, PairingRequest } from '@shared/models'
import type { RemoteComputerInfo } from '@shared/ipc'
import { HostError, LoopbackTransport } from '../client/host-client'
import { refKey, type BotRef } from '../lib/bot-ref'
import { Observable } from '../lib/observable'
import { undoOnFailure } from '../lib/undo-on-failure'
import { account } from './account'
import { analytics } from './analytics'
import { BotStore } from './bot-store'
import { CloudModel } from './cloud'
import { CloudComputerModel } from './cloud-computer'
import { DeviceComputerOrder } from './computer-order'
import { ComputerAccess } from './computer-access'

export interface RosterItem {
  ref: BotRef
  bot: Bot
  computer: Computer
  store: BotStore
}

/** `bot` of `store`'s computer as a roster row. */
export function rosterItem(store: BotStore, bot: Bot): RosterItem {
  return { ref: { computerId: store.computer.id, botId: bot.id }, bot, computer: store.computer, store }
}

/** A device asking a computer this app manages for access. */
export interface Approval {
  id: string
  store: BotStore
  request: AccessRequest
}

/** A signed-in phone asking a computer this app manages, in no account, to let it in and join its account. */
export interface PairingAsk {
  id: string
  store: BotStore
  request: PairingRequest
}

/**
 * The window's model: this computer's own host (from the main process), one `BotStore` per
 * computer, the selection, and what the menu bar shows. Mirrors kit's `AccountStore`.
 */
export class AppModel extends Observable {
  host: HostSnapshot = { state: { kind: 'starting' }, local: null, dev: false, logPath: '', remote: [], clientOnly: false }
  /** A `codync://pair` link opened on this computer, waiting for the Connect field to show it. */
  pendingPairLink: string | null = null
  computers: Computer[] = []
  stores = new Map<string, BotStore>()
  selection: BotRef | null = null
  refreshing = false
  lastError: string | null = null
  /** Codync Screen waits for the user to allow it in System Settings → Login Items. */
  screenNeedsApproval = false
  screenError: string | null = null
  /** The computer whose screen is open in the viewer (another computer: this one's screen is right here). */
  screenComputer: string | null = null
  /** The bot the viewer was opened to watch: it starts by looking rather than taking over. */
  screenWatching: string | null = null
  private screenSynced = false
  /** Whether the account was signed in when last seen; null until its state first arrives. */
  private signedIn: boolean | null = null
  /** Approvals closed with "later"; they come back when the request changes (its code arrives). */
  private deferred = new Set<string>()
  private answeredPairings = new Set<string>()
  private storeSubscriptions = new Map<string, () => void>()

  /** The signed-in account's side of this computer (claims, cloud default, account computers). */
  readonly computerAccess: ComputerAccess
  readonly computerOrder: DeviceComputerOrder
  readonly cloud: CloudModel
  /** The account's Codync Cloud computer (Settings → Computers & devices). */
  readonly cloudComputer: CloudComputerModel

  constructor(private mirrors = true) {
    super()
    this.computerAccess = new ComputerAccess(this)
    this.computerOrder = new DeviceComputerOrder()
    this.cloud = new CloudModel(this)
    this.cloudComputer = new CloudComputerModel(this)
    account.subscribe(() => this.noteAccount())
  }

  setError(message: string | null) {
    this.lastError = message
    this.changed()
  }

  /** A pairing link opened from outside: the empty state (or Settings) shows it filled in. */
  showPairLink(link: string) {
    this.pendingPairLink = link
    this.changed()
  }

  /** Pairs a link and returns the computer's error text, or null on success: the one place both forms call. */
  async pairFromLink(link: string): Promise<string | null> {
    if (!link.trim()) return null
    try {
      await window.codync.remote.add(link)
      this.clearPendingPairLink()
      return null
    } catch (error) {
      return error instanceof Error ? error.message : String(error)
    }
  }

  /** The computers paired from a link, as `remote:change` reports them (pairing and forgetting don't touch the host). */
  setRemoteComputers(list: RemoteComputerInfo[]) {
    this.host = { ...this.host, remote: list }
    this.changed()
  }

  clearPendingPairLink() {
    if (this.pendingPairLink === null) return
    this.pendingPairLink = null
    this.changed()
  }

  async start() {
    window.codync.host.onChange((s) => this.setHost(s))
    if (this.mirrors) {
      // Once per launch; it goes out when this computer's host first answers.
      analytics.track({ event: 'app_opened', at_login: window.codync.openedAtLogin })
      window.codync.app.onCommand((c) => c.kind === 'windowOpened' && analytics.track({ event: 'window_opened' }))
    }
    this.setHost(await window.codync.host.snapshot())
  }

  private setHost(snapshot: HostSnapshot) {
    const old = this.host.local
    this.host = snapshot
    const local = snapshot.local
    this.connectAnalytics(local)
    if (!this.mirrors) return this.changed()
    if (local && (old?.computerId !== local.computerId || old.token !== local.token || !this.stores.has(local.computerId))) {
      if (old && old.computerId !== local.computerId) this.detach(old.computerId)
      const cached = this.computers.find((c) => c.id === local.computerId)
      const computer: Computer = cached ?? { id: local.computerId, name: 'This computer', signKey: '', urls: [] }
      const store = new BotStore(computer, true, () => new LoopbackTransport(local.baseURL, local.token))
      this.attach(computer, store)
      store.subscribe(() => this.syncScreen(store))
    } else if (!local && old) {
      this.detach(old.computerId)
    }
    this.changed()
  }

  openScreen(computerId: string | null, watching: string | null = null) {
    this.screenComputer = computerId
    this.screenWatching = computerId ? watching : null
    this.changed()
  }

  /** Whether another computer's screen can be opened in the viewer now. */
  canOpenScreen(store: BotStore) {
    return store !== this.local && !!store.screen && store.shownConnection.kind === 'online' && !store.mismatch
  }

  /** The computer's own host store. */
  get local(): BotStore | null {
    return this.host.local ? (this.stores.get(this.host.local.computerId) ?? null) : null
  }

  attach(computer: Computer, store: BotStore) {
    this.detach(computer.id)
    this.computers = [...this.computers.filter((c) => c.id !== computer.id), computer]
    this.stores.set(computer.id, store)
    store.onComputerChanged = (c) => {
      this.computers = this.computers.map((x) => (x.id === c.id ? c : x))
      this.changed()
    }
    store.onRosterChanged = () => this.changed()
    store.onAlert = ({ botId, ...alert }) => window.codync.notifications.show({ ref: refKey({ computerId: computer.id, botId }), ...alert })
    // Kit views select a new bot on their own store; that becomes the window's selection.
    this.storeSubscriptions.set(computer.id, store.subscribe(() => {
      if (store.selection) {
        const botId = store.selection
        store.selection = null
        this.select({ computerId: computer.id, botId })
      }
    }))
    store.start()
    this.changed()
  }

  detach(id: string) {
    this.storeSubscriptions.get(id)?.()
    this.storeSubscriptions.delete(id)
    this.stores.get(id)?.retire()
    this.stores.delete(id)
    this.computers = this.computers.filter((c) => c.id !== id)
    if (this.selection?.computerId === id) this.selection = null
    this.changed()
  }

  /** ⌘R, as the iPhone's pull to refresh: reconnect every computer and reload the account's computers. */
  async refresh() {
    if (this.refreshing) return
    this.refreshing = true
    this.changed()
    try {
      // Keep even a local refresh visible long enough to acknowledge the shortcut.
      const results = await Promise.allSettled([
        new Promise((resolve) => setTimeout(resolve, 600)),
        ...[...this.stores.values()].map((store) => store.refreshStream()),
        this.cloud.refresh(),
      ])
      const failure = results.find((result) => result.status === 'rejected')
      if (failure?.status === 'rejected') this.setError(String(failure.reason instanceof Error ? failure.reason.message : failure.reason))
    } finally {
      this.refreshing = false
      this.changed()
    }
  }

  store(id: string) {
    return this.stores.get(id) ?? null
  }

  /** Every computer's visible bots, computer by computer, each in its roster order. */
  get roster(): RosterItem[] {
    return this.botsOnEveryComputer((store) => store.roster)
  }

  /** Every computer's box of threads without a bot, where one started. */
  get plainBoxes(): RosterItem[] {
    return this.botsOnEveryComputer((store) => (store.plainBox ? [store.plainBox] : []))
  }

  private botsOnEveryComputer(bots: (store: BotStore) => Bot[]): RosterItem[] {
    const items: RosterItem[] = []
    for (const computer of this.computers) {
      const store = this.stores.get(computer.id)
      if (!store) continue
      for (const bot of bots(store)) items.push(rosterItem(store, bot))
    }
    return items
  }

  select(ref: BotRef | null) {
    this.selection = ref
    this.changed()
  }

  get selectedStore() {
    return this.selection ? this.store(this.selection.computerId) : null
  }

  /** Computers this app manages over loopback (itself and SSH tunnels), this one first: they take approvals and pairing. */
  get managedStores() {
    return [...this.stores.values()].filter((s) => s.isLoopback).sort((a, b) => Number(b === this.local) - Number(a === this.local))
  }

  get approvals(): Approval[] {
    return this.managedStores.flatMap((store) =>
      store.accessRequests.map((request) => ({ id: `${store.computer.id}/${request.requestId}`, store, request })),
    )
  }

  /** The approval to show now: the first one not put off, or put off before its code arrived. */
  get currentApproval(): Approval | null {
    return this.approvals.find((a) => !this.deferred.has(deferKey(a))) ?? null
  }

  deferApproval(a: Approval) {
    this.deferred.add(deferKey(a))
    this.changed()
  }

  /** Brings every waiting request back (the menu's Review). */
  reviewApprovals() {
    this.deferred.clear()
    this.changed()
  }

  async decide(a: Approval, approve: boolean) {
    const client = await a.store.ready()
    await client.call('decideAccessRequest', { requestId: a.request.requestId, approve }, 30_000)
  }

  /** Phones waiting to be let in, without those answered here (the host's event takes them off a moment later). */
  get pairingAsks(): PairingAsk[] {
    return this.managedStores
      .flatMap((store) => store.pairingRequests.map((request) => ({ id: `${store.computer.id}/${request.requestId}`, store, request })))
      .filter((ask) => !this.answeredPairings.has(ask.id))
  }

  decidePairing(ask: PairingAsk, approve: boolean, join?: boolean) {
    this.answeredPairings.add(ask.id)
    this.changed()
    const answer = ask.store.ready().then((client) => client.call('decidePairing', { requestId: ask.request.requestId, approve, join }, 30_000))
    // The host may not have the answer: the question comes back.
    return undoOnFailure(answer, () => {
      this.answeredPairings.delete(ask.id)
      this.changed()
    }, (message) => this.setError(message))
  }

  get needsAttention() {
    return this.roster.some((i) => i.bot.status === 'needsYou') || this.approvals.length > 0
  }

  get working() {
    return this.roster.filter((i) => i.bot.status === 'working' || i.bot.status === 'needsYou').length
  }

  get errorMessage(): string | null {
    if (this.lastError) return this.lastError
    for (const store of this.stores.values()) {
      if (store.quietError) continue
      if (store.lastError) return store.lastError
    }
    return null
  }

  /** Remote screen: starts/stops Codync Screen and tells the host (it only accepts this from the computer itself). */
  async setRemoteScreen(on: boolean) {
    const local = this.local
    if (!local) return
    try {
      this.screenNeedsApproval = (await window.codync.app.setScreenAgent(on)).needsApproval
      await local.setScreenEnabled(on)
      this.screenError = null
    } catch (error) {
      this.screenError = error instanceof Error ? error.message : String(error)
    }
    this.changed()
  }

  /** Once per launch, keeps the agent registered while the host has Remote screen on. */
  private syncScreen(store: BotStore) {
    if (this.screenSynced || !store.screen) return
    this.screenSynced = true
    void window.codync.app.syncScreenAgent(store.screen.enabled).then((r) => {
      this.screenNeedsApproval = r.needsApproval
      this.changed()
    }).catch((error: unknown) => {
      this.screenError = error instanceof Error ? error.message : String(error)
      this.changed()
    })
  }

  /** App-level analytics go out through this computer's host (`track`) once it answers; null holds them. */
  private connectAnalytics(local: LocalHost | null) {
    if (!local) return analytics.connect(null)
    const transport = new LoopbackTransport(local.baseURL, local.token)
    analytics.connect(async (event) => {
      try {
        await transport.call('track', trackBody(event), 10_000)
      } catch (error) {
        // Unreachable: kept for the next try. Refused (a host without this event): dropped.
        if (error instanceof HostError && error.isTransient) throw error
        console.warn(`track ${event.event} failed`, error)
      }
    })
  }

  /** Sign-in and sign-out, not the state restored at launch. */
  private noteAccount() {
    if (!account.isReady) return
    const now = account.isSignedIn
    if (this.signedIn !== null && now !== this.signedIn) analytics.track(now ? { event: 'signed_in', provider: account.provider ?? undefined } : { event: 'signed_out' })
    this.signedIn = now
  }

  clearErrors() {
    this.lastError = null
    for (const store of this.stores.values()) store.lastError = null
    this.changed()
  }
}

const deferKey = (a: Approval) => `${a.id}/${a.request.code ?? ''}`
