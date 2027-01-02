import {
  type BrowserDetails,
  type BrowserFrame,
  type BrowserInput,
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
import { everyone, type GroupCandidate } from '@shared/groups-across'
import { localEntryId } from '@shared/threads'
import { OLD_MAX_THREADS, type ThreadModel, type ThreadOptions, type ThreadSetup, type WorkTask } from '@shared/work'
import { normalizePlanText, type PlanText } from '@shared/plans'
import type { Login } from '@shared/fallbacks'
import type { HostClient } from '../client/host-client'
import { readSharedFile } from '../../shared/files.ts'
import { errorText } from '../lib/error-text'
import { latestOnly } from '../lib/latest-only'
import { trNow } from '../lib/tr-now.ts'
import { prefs } from '../lib/prefs'
import { noteActiveDay } from '../lib/use-kofi-ask'
import { updatePayload } from './bot-draft'
import { BotExport } from './bot-import'
import { FileDownloads } from './file-downloads'
import { BotLead } from './bot-lead'
import { BotSections } from './bot-sections'
import { DevServerCommands } from './dev-servers'
import { RemoteComputerCalls } from './bot-computers'
import { BotSync, sleep } from './bot-sync'
import { fileSize, filesToResend, type OutgoingFile } from './outgoing-files.ts'
import { canRecall, canRecallStopped, refusalText, stopNotice, type RecallAnswer } from '@shared/recall'
import { refilled } from '@shared/rewind'
import { parseTaskWords, type TaskWords } from '@shared/task-words'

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

export const QUICK_REACTIONS = ['👍', '❤️', '😂', '🎉', '👀', '✅']

/** How many older pages opening a task's card loads to find it, like the iPhone. */
const CARD_PAGES = 5

/**
 * One computer's mirror (bots, transcripts), kept by one events stream (catch-up since
 * `rev`, then live). Port of kit's `BotStore`.
 */
export class BotStore extends BotSync {
  conversationJump: { botId: string; entryId: string } | null = null

  jumpToExchange(botId: string, entryId?: string) {
    this.conversationJump = entryId ? { botId, entryId } : null
    this.changed()
  }


  readonly fileDownloads = new FileDownloads(() => this.changed())
  readonly lead = new BotLead(() => this.bots, () => this.changed(), (op, undo) => this.perform(op, true, undo))
  readonly sections = new BotSections(() => this.bots, () => this.changed(), (op, undo) => this.perform(op, true, undo))
  readonly devServers = new DevServerCommands((op) => this.perform(op), (op) => this.withLink(op))
  /** A bot's other computers (`botComputers` and the calls that change them). */
  readonly remoteComputers = new RemoteComputerCalls((op) => this.withLink(op))
  readonly botExport = new BotExport(this)
  /** How many threads started on the Threads page are on their way: the computer hasn't answered yet (a workflow's chat has a page of its own). */
  startingThreads = 0

  override retire() { this.fileDownloads.retire(); super.retire() }

  private outgoingFiles = new Map<string, OutgoingFile[]>()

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
        // Safe to repeat: the computer skips a nonce it already has.
        const e = await this.withLink(async (client) => {
          const pending = this.outgoingFiles.get(nonce)
          const ids = pending ? await uploadFiles(client, botId, pending) : null
          return client.send(botId, trimmed, nonce, ids, pasted, replyTo, call)
        }, true)
        this.outgoingFiles.delete(nonce)
        this.upsert(e)
        this.changed()
        // Only once it arrived, so a resend counts once.
        noteActiveDay()
        if (!call) prefs.promptsSent.set(prefs.promptsSent.get() + 1)
      } catch (error) {
        if (this.outgoingFiles.has(nonce)) this.lastError = `Couldn't send the files: ${error instanceof Error ? error.message : error}`
        this.markLocal(nonce, botId, 'failed')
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
    if (entry.data.clientNonce) this.outgoingFiles.delete(entry.data.clientNonce)
    this.dropEntry(entry)
    this.changed()
    this.scheduleSave()
  }

  private dropEntry(entry: Entry) {
    this.entries.set(entry.botId, (this.entries.get(entry.botId) ?? []).filter((e) => e.id !== entry.id))
  }

  private markLocal(nonce: string, botId: string, status: string) {
    const list = this.entries.get(botId)
    const i = list?.findIndex((e) => e.id === `local-${nonce}`) ?? -1
    if (!list || i < 0) return
    const next = [...list]
    next[i] = { ...next[i]!, data: { ...next[i]!.data, status } }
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

  /** The picked mode that waits for the next turn is put in effect now: the running turn, the bot's chat's or with
   *  `taskId` that thread's, stops and goes on in it. */
  applyModeNow(botId: string, taskId?: string) {
    void this.perform((c) => c.call('applyModeNow', taskId ? { botId, taskId } : { botId }))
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
    try {
      // Safe to repeat: the computer ends a call once.
      const { entry } = await this.withLink((c) => c.call<{ entry: Entry | null }>('endCall', { botId, callId: call, seconds, lines }), true)
      if (entry) this.upsert(entry)
    } catch (error) {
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

  /** A routine's run takes messages here, and can be renamed, like any thread (`hello.routineRunsTalk`). */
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
    this.startingThreads += setup.workflow ? 0 : 1
    // Its files go to the bot first (without one, to the computer's box of threads without a bot).
    const started = await this.withLink(async (c) => {
      const attachments = files.length ? await uploadFiles(c, botId ?? '', files) : undefined
      return c.call<{ botId: string; taskId: string }>('startThread', { ...(botId ? { botId } : {}), text: text.trim(), setup, ...(attachments ? { attachments } : {}) })
    }).finally(() => { this.startingThreads -= setup.workflow ? 0 : 1 })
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
    if (this.hello?.threadKeepDays === undefined || this.connection.kind !== 'online') return
    this.olderThreads
      .loadNext(async (before) => (await this.ready()).call('olderThreads', before === undefined ? {} : { before }))
      .then(() => this.scheduleSave())
      .catch((e: unknown) => this.setError(errorText(e)))
  }

  /** The thread of task `taskId` and its bot, whichever that is: in its work, or among the older threads held. */
  threadOf(taskId: string): { bot: Bot; task: WorkTask } | undefined {
    for (const bot of this.bots.values()) {
      const task = bot.work.find((t) => t.id === taskId && t.thread)
      if (task) return { bot, task }
    }
    const older = this.olderThreads.held(taskId)
    const bot = older && this.bots.get(older.botId)
    return bot && older.thread ? { bot, task: older } : undefined
  }

  /** Whether `botId`'s thread `taskId` can be shown (`threadOf`): in a bot's work, else found among the older threads;
   * one that is gone says so. */
  async findThread(botId: string, taskId: string): Promise<boolean> {
    if (this.threadOf(taskId)) return true
    try {
      if (this.hello?.threadKeepDays !== undefined) await this.olderThreads.find(taskId, async (before) =>
        (await this.ready()).call('olderThreads', { botId, ...(before === undefined ? {} : { before }) }))
      const found = !!this.threadOf(taskId)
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
    void this.perform(async (c) => {
      const res = await c.call<{ entry: Entry }>('react', { entryId: entry.id, emoji })
      this.upsert(res.entry)
      this.changed()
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

  /** Has a queued message handled now (`steer`), or the answer a choice card waits with: the computer's update takes it
   *  out of the queue, or the wait off its card. A message in a `thread` is named by its bot and task, never by its own
   *  id. */
  steer(entry: Entry, thread?: ThreadRef) {
    this.answer(entry, 'steer', (c) => c.call('steer', { botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id }))
  }

  /** Edit on a queued message (`recallQueued`): once the computer takes it out of the queue, its words go to the message
   *  box `draftKey` before what was there, its files with the box's (still on the computer, sent again by id), and
   *  what was pasted goes with the next send. Its quote comes back for the caller (`restoreReply`). Too late (the
   *  agent has it) or gone, the box stays and the reason shows. Its row's buttons wait meanwhile. */
  recallQueued(entry: Entry, { thread, draftKey, via = 'button', restoreReply }: {
    thread?: ThreadRef; draftKey: string; via?: 'button' | 'key'; restoreReply?: (quote: ReplyQuote) => void
  }) {
    const draftMerged = !!this.composerDrafts.get(draftKey).trim() || this.draftFiles.get(draftKey).length > 0
    this.answer(entry, 'edit', async (c) => {
      const res = await c.call<RecallAnswer>('recallQueued', {
        botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id, via, draftMerged,
      })
      if (res.refused) {
        this.lastError = trNow(refusalText(res.refused))
        return
      }
      this.refill(res, { thread, draftKey, via, restoreReply })
    })
  }

  /** A message back from the computer goes to the box `draftKey`: its words before what was there, its files with
   *  the box's (still on the computer, sent again by id), what was pasted with the next send, and its quote to the
   *  caller (`restoreReply`). */
  private refill(res: RecallAnswer, { thread, draftKey, via, restoreReply }: {
    thread?: ThreadRef; draftKey: string; via: 'button' | 'key'; restoreReply?: (quote: ReplyQuote) => void
  }) {
    const text = refilled(res.text ?? '', this.composerDrafts.get(draftKey))
    this.composerDrafts.set(draftKey, text)
    const back: OutgoingFile[] = (res.attachments ?? []).map((a) => ({
      id: a.id, name: a.name, size: a.size, uploaded: true, data: attachmentCache.get(a.id) ?? new Uint8Array(),
    }))
    if (back.length) this.draftFiles.set(draftKey, [...back, ...this.draftFiles.get(draftKey)])
    if (res.pasted?.length) this.composerDrafts.addPasted(draftKey, res.pasted)
    if (res.replyTo && !thread) restoreReply?.(res.replyTo)
    this.lastRecall = { draftKey, at: Date.now(), text, via }
  }

  /** ↑ in a box: `last`, the last message queued there, comes back to edit; false when none waits, the host can't or
   *  it is already on its way. */
  recallLast(last: Entry | undefined, opts: { thread?: ThreadRef; draftKey: string; restoreReply?: (quote: ReplyQuote) => void }): boolean {
    if (!last || !canRecall(this.hostVersion?.version) || this.answering.has(last.id) || last.data.steering) return false
    this.recallQueued(last, { ...opts, via: 'key' })
    return true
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

  /** Takes back a queued message (`unqueue`): gone at once, back if the computer refuses. */
  unqueue(entry: Entry, thread?: ThreadRef) {
    const show = (e: Entry) => {
      if (thread) this.mergeThread(entry.botId, [e])
      else this.upsert(e)
      this.changed()
    }
    show({ ...entry, data: { ...entry.data, status: 'cancelled', removed: true } })
    void this.perform((c) => c.call('unqueue', { botId: thread?.botId ?? entry.botId, taskId: thread?.taskId, entryId: entry.id }), true, () => show(entry))
  }

  /**
   * Writes to the thread of the bot's task (`send` with `taskId`): the message shows in the thread's transcript at
   * once, and the computer's own entry replaces it (queued while the thread's turn runs; the first one to an ended
   * task reopens it). A refusal leaves it as failed and says why. `nonce` again sends the same message once more.
   */
  sendToThread(thread: ThreadRef, threadId: string, text: string, { files = [], nonce = crypto.randomUUID() }: { files?: OutgoingFile[]; nonce?: string } = {}) {
    const trimmed = text.trim()
    if ((!trimmed && !files.length) || this.retired) return
    const show = (e: Entry) => {
      this.mergeThread(threadId, [e])
      this.changed()
    }
    const data: Entry['data'] = { text: trimmed, status: 'sending', clientNonce: nonce }
    if (files.length) {
      data.attachments = files.map((f) => ({ id: f.id, name: f.name, size: fileSize(f) }))
      this.outgoingFiles.set(nonce, files)
    }
    const local: Entry = {
      id: localEntryId(nonce), seq: Number.MAX_SAFE_INTEGER, botId: threadId, rev: 0, kind: 'user',
      turn: 0, data, createdAt: Date.now(), updatedAt: 0,
    }
    show(local)
    // Safe to repeat: the computer answers a nonce it already has with the same entry.
    void this.withLink(async (c) => {
      const pending = this.outgoingFiles.get(nonce)
      const attachments = pending ? await uploadFiles(c, thread.botId, pending, thread.taskId) : undefined
      return c.call<{ entry: Entry }>('send', { ...thread, text: trimmed, clientNonce: nonce, ...(attachments ? { attachments } : {}) })
    }, true).then(
      (res) => {
        noteActiveDay()
        this.outgoingFiles.delete(nonce)
        show({ ...res.entry, data: res.entry.data ?? {} })
      },
      (error: unknown) => {
        this.lastError = errorText(error)
        // Unless the computer's copy came in on the events stream after all.
        if (this.threadEntriesOf(threadId).some((e) => e.id === local.id)) show({ ...local, data: { ...local.data, status: 'failed' } })
        else this.changed()
      },
    )
  }

  /** Resend on a message that never reached the thread: the same nonce, with its files while this app still holds them. */
  resendToThread(thread: ThreadRef, entry: Entry) {
    const files = filesToResend(entry, this.outgoingFiles)
    if (!files) return this.setError(trNow("This message's files aren't on this device anymore. Delete it and attach them again."))
    this.sendToThread(thread, entry.botId, entry.data.text ?? '', { files, nonce: entry.data.clientNonce })
  }

  /** Takes a message that never reached the thread out of its transcript. */
  discardFromThread(entry: Entry) {
    if (entry.data.clientNonce) this.outgoingFiles.delete(entry.data.clientNonce)
    this.mergeThread(entry.botId, [{ ...entry, data: { ...entry.data, removed: true } }])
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

  /** Whether the bot has a browser of its own; the first one on has the computer download it. */
  setBrowser(bot: Bot, browser: boolean) {
    this.patchBot(bot, { browser })
  }

  /** The browser a bot of this computer can get; undefined before hello or on older hosts. */
  get browser() {
    return this.hello?.browser
  }

  /** The tabs chat or thread `id` has open in its bot's browser. */
  openBrowser(id: string) {
    return this.browser?.open?.find((open) => open.botId === id) ?? null
  }

  async shareBrowserAddress(id: string, address: string) {
    const client = this.live
    if (!client || this.shownConnection.kind !== 'online' || !this.browser?.shareAddress) return false
    try {
      await client.call('browserShare', { botId: id, address }, 60_000)
      return true
    } catch {
      return false
    }
  }

  async inspectBrowser(id: string) {
    const client = await this.ready()
    return client.call<BrowserDetails>('browserSession', { botId: id })
  }

  // In memory only. A pending takeover must finish before an immediate sheet dismissal can return it.
  private readonly browserGrants = new Map<string, Promise<string | undefined>>()

  private readonly interruptedBrowsers = new Map<string, string>()

  canRetakeBrowser(id: string) { return this.interruptedBrowsers.has(id) }

  async browserFrame(id: string, after: number, instance?: string): Promise<BrowserFrame> {
    const grant = this.browserGrants.get(id)
    try {
      const lease = await grant
      const client = this.live
      if (!client) throw new Error('The connection to the browser was lost. Trying again…')
      const frame = await client.call<BrowserFrame>('browserFrame', { botId: id, after, instance, lease })
      if (this.live !== client) throw new Error('The connection to the browser was lost. Trying again…')
      if (grant !== this.browserGrants.get(id)) return this.browserFrame(id, 0)
      if (!frame.open || frame.control !== 'user') this.browserGrants.delete(id)
      if (!frame.open || frame.control === 'bot') this.interruptedBrowsers.delete(id)
      if (frame.open && frame.control === 'user' && !grant) return { ...frame, control: 'elsewhere' }
      return frame
    } catch (failure) {
      const lease = await grant?.catch(() => undefined)
      if (grant === this.browserGrants.get(id)) {
        if (lease) this.interruptedBrowsers.set(id, lease)
        this.browserGrants.delete(id)
      }
      throw failure
    }
  }

  /** A keystroke never waits for a reconnect or a future takeover. */
  async browserInput(id: string, inputs: BrowserInput[]) {
    const client = this.live
    const grant = this.browserGrants.get(id)
    const lease = await grant
    if (!client || !grant || client !== this.live || grant !== this.browserGrants.get(id)) return
    await client.call('browserInput', { botId: id, inputs, lease })
  }

  private acquireBrowser(id: string, method: 'browserOpen' | 'browserControl', instance?: string) {
    const client = this.live
    if (!client) return Promise.resolve(false)
    const prior = this.browserGrants.get(id)
    if (prior && method !== 'browserOpen') return Promise.resolve(false)
    const grant = (async () => {
      const lease = await prior ?? this.interruptedBrowsers.get(id)
      if (client !== this.live) throw new Error('The connection to the browser was lost. Trying again…')
      const reply = await client.call<{ lease?: string }>(method, { botId: id, take: true, instance, lease, leased: true }, 60_000)
      this.interruptedBrowsers.delete(id)
      return reply.lease
    })()
    this.browserGrants.set(id, grant)
    return this.perform(() => grant, false, () => {
      if (grant === this.browserGrants.get(id)) this.browserGrants.delete(id)
    })
  }

  async controlBrowser(id: string, take: boolean, instance?: string) {
    if (take) return this.acquireBrowser(id, 'browserControl', instance)
    const grant = this.browserGrants.get(id)
    const client = this.live
    if (!client || !grant) return false
    return this.perform(async (current) => {
      const lease = await grant
      if (current !== client || grant !== this.browserGrants.get(id)) return
      await client.call('browserControl', { botId: id, take: false, lease })
      if (grant === this.browserGrants.get(id)) this.browserGrants.delete(id)
    })
  }

  startBrowser(id: string) {
    return this.acquireBrowser(id, 'browserOpen')
  }

  stopBrowser(id: string, instances?: Record<string, string>) {
    void this.perform((c) => c.call('browserStop', { botId: id, instances }))
  }

  closeBrowserTab(botId: string, instance: string, tab: string, refresh: () => void) {
    void this.perform(async (c) => {
      await c.call('browserCloseTab', { botId, instance, tab })
      refresh()
    })
  }

  setBrowserPreference(change: { idleMinutes: 10 | 30 } | { botId: string; reminders: boolean }) {
    void this.perform((c) => c.call('browserPreferences', change))
  }

  /** Tries the browser's download again. */
  installBrowser() {
    void this.perform((c) => c.call('browserInstall', {}))
  }

  /** Deletes what the bot kept in its browser: sign-ins, cookies, downloads. */
  deleteBrowserData(bot: Bot) {
    void this.perform((c) => c.call('browserDeleteData', { botId: bot.id }))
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
    this.forgetConversations(bot.id)
    this.bots.delete(bot.id)
    this.entries.delete(bot.id)
    this.onRosterChanged?.()
    this.changed()
    void this.perform((c) => c.call('deleteBot', { botId: bot.id }), true)
  }

  /** The bots of the user's other computers that a group here can take in, as this one last said (`askGroupBots`). */
  groupBots: GroupCandidate[] = []

  /** Asks for `groupBots`. They stay as they were on a computer that takes none, or while it doesn't say. */
  askGroupBots() {
    if (!this.hello?.groupsAcross || !this.client) return
    this.client.groupBots()
      .then((bots) => {
        this.groupBots = bots
        this.changed()
      })
      .catch((error: unknown) => console.warn('groupBots failed', error))
  }

  /** Creates a group chat (or opens the one these bots already share) and selects it. */
  async createGroup(name: string, description: string, { members, remoteMembers }: Pick<GroupDraft, 'members' | 'remoteMembers'>) {
    const draft: GroupDraft = { kind: 'group', name, description, members, remoteMembers }
    const res = await (await this.ready()).call<{ bot: Bot }>('createBot', draft)
    const bot = this.putHostBot(normalizeBot(res.bot))
    this.selection = bot.id
    this.onRosterChanged?.()
    this.changed()
    return bot
  }

  async updateGroup(draft: GroupDraft) {
    const res = await (await this.ready()).call<{ bot: Bot }>('updateBot', draft)
    this.putHostBot(normalizeBot(res.bot))
    this.changed()
  }

  /** Takes one bot out of a group; an automatic "Alice, Bob" name follows the new roster. */
  removeMember(group: Bot, memberId: string) {
    const members = group.members.filter((m) => m !== memberId)
    const remoteMembers = group.remoteMembers.filter((m) => m.id !== memberId)
    const autoName = (ids: string[]) => ids.map((id) => this.side(id)?.name).join(', ')
    const name = group.name === autoName(everyone(group)) ? autoName(everyone({ members, remoteMembers })) : group.name
    this.bots.set(group.id, { ...group, name, members, remoteMembers })
    this.changed()
    const draft: GroupDraft = {
      id: group.id, kind: 'group', name, description: group.description, members, pinned: group.pinned,
      ...(group.remoteMembers.length ? { remoteMembers: remoteMembers.map(({ id }) => ({ id })) } : {}),
    }
    void this.perform((c) => c.call('updateBot', draft), true)
  }

  /** What a voice call carried, from the computer: the loaded chat may not reach back to it. */
  async callEntries(botId: string, call: string): Promise<Entry[]> {
    return (await (await this.ready()).call<{ entries: Entry[] }>('callEntries', { botId, callId: call })).entries
  }

  /** A thread's transcript, from the computer; it also goes into the watched thread's (`threadEntriesOf`). */
  async loadThread(botId: string, threadId: string): Promise<Entry[]> {
    const res = await (await this.ready()).call<{ entries: Entry[] }>('threadEntries', { botId, threadId })
    const entries = res.entries.map((e) => ({ ...e, data: e.data ?? {} }))
    this.mergeThread(threadId, entries)
    this.changed()
    return entries
  }

  /** What `taskId` was handed out with and what was said about it since; `opened`: its details have just been opened. */
  async taskWords(botId: string, taskId: string, opened: boolean): Promise<TaskWords> {
    return parseTaskWords(await (await this.ready()).call('taskWords', { botId, taskId, opened }))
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
    const client = await this.ready()
    const res = draft.id
      ? await client.call<{ bot: Bot }>('updateBot', { ...draft, model: draft.model ?? null })
      : await client.call<{ bot: Bot }>('createBot', draft)
    const bot = this.putHostBot(normalizeBot(res.bot))
    this.onRosterChanged?.()
    this.changed()
    return bot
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

  /** The page of entries before the loaded ones; whether it brought any (false when there was none to ask for or it
   * failed). */
  async loadOlder(botId: string): Promise<boolean> {
    // Held while everything is fetched again, like `canLoadOlder`.
    if (!this.client || this.refetched || this.historyComplete.has(botId)) return false
    const first = this.allEntries(botId).find((e) => e.seq > 0 && e.seq !== Number.MAX_SAFE_INTEGER)?.seq ?? Number.MAX_SAFE_INTEGER
    try {
      const older = await this.client.history(botId, first, 100)
      if (older.length < 100) this.historyComplete.add(botId)
      for (const e of older) this.upsert(e)
      this.changed()
      return older.length > 0
    } catch (error) {
      console.warn('history failed', error)
      return false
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

  /** The card waiting in the bot's chat for task `taskId` (the one its host names, `work[].card`), older pages loaded
   * until it is there (`CARD_PAGES` at most). */
  async cardOf(botId: string, taskId: string): Promise<Entry | undefined> {
    const id = this.bots.get(botId)?.work.find((t) => t.id === taskId)?.card?.id
    if (!id) return undefined
    const find = () => this.allEntries(botId).find((e) => e.id === id)
    let found = find()
    for (let page = 0; !found && page < CARD_PAGES && this.canLoadOlder(botId); page++) {
      await this.loadOlder(botId)
      found = find()
    }
    return found
  }

  setSelection(id: string | null) {
    this.selection = id
    this.changed()
  }
}

// ponytail: in-memory attachment cache; a disk cache (main process) if relaunches refetching hurts.
const attachmentCache = new Map<string, Uint8Array>()
/** Uploads `files` for one message (to the thread of `taskId` when given), each cached as sent; their upload ids. */
async function uploadFiles(client: HostClient, botId: string, files: OutgoingFile[], taskId?: string): Promise<string[]> {
  const ids: string[] = []
  for (const file of files) {
    // A recalled message's file is on the computer already.
    if (file.uploaded) {
      ids.push(file.id)
      continue
    }
    const id = crypto.randomUUID()
    await client.upload(botId, id, file.name, file.data, taskId)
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
