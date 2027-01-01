import { AUTO_MODE } from '@shared/agent-mode'
import { defaultLimits } from '@shared/limits'
import type { CallError } from '@shared/ipc'
import { isChat, isReplyable, normalizeBot, quoteOf, type Bot, type BotDraft, type Entry, type GroupDraft, type SandboxChange } from '@shared/models'
import { isLive, MAX_THREADS, normalizeWork, wireMaxThreads } from '@shared/work'
import * as story from './story'
import * as catalog from './catalog'
import { DemoMcpClients } from './mcp-clients'
import { demoModels } from './models'
import { DemoNetwork } from './network'
import { demoOnly, demoRefusal } from './notice'
import { changedSandbox, demoSandbox } from './sandbox'

// An in-memory codync-host for the website demo: the methods the renderer calls, with the
// host's JSON shapes (host/src/api/), and the events stream (hello, then catch-up in rev
// order, then live). Every mutation stamps a global rev, like the real host.

const TYPING_MS = 1500

/** More than the demo has: what the host also says it can do, and answers that come before the demo's own. */
export interface MoreStory {
  hello: object
  answer(computer: story.DemoComputer, method: string, body: Record<string, unknown>): object | null
}

export class FakeHost {
  private rev = 0
  private seq = 0
  private bots = new Map<string, Bot>()
  private entries: Entry[] = []
  /** The threads' transcripts, each entry under its thread's id. */
  private threadEntries: Entry[] = []
  /** What each seeded task was given (`taskWords`), by task id. */
  private words = new Map<string, object>()
  /** The seeded plan threads' plans, by task id. */
  private plans = new Map<string, { title: string; text: string; savedAt: number }>()
  private listeners = new Set<(line: string) => void>()
  private turns = new Map<string, number>()
  private nextReply = new Map<string, number>()
  /** Already chosen, so the demo never asks for consent. */
  private analytics = true
  private threadKeepDays = 30
  private botThreadStatus = false
  private autoResend = true
  private readonly network: DemoNetwork
  private readonly mcpClients = new DemoMcpClients()

  constructor(
    readonly version: string,
    private readonly computer: story.DemoComputer,
    /** What the UI screenshots add to the demo (screens.ts); null on the website. */
    private readonly more: MoreStory | null = null,
    now = Date.now(),
  ) {
    // A change goes out as the host's `network` event, like a member's presence would.
    this.network = new DemoNetwork(computer, (network) => this.emit({ type: 'network', network }))
    for (const b of computer.bots) {
      // Each bot lives in its own folder and works on the demo's project (a git repository), as a host with projects has it.
      const place = b.kind === 'group' ? { cwd: '', limits: defaultLimits() } : { limits: defaultLimits(), ...home(b.id), projects: [story.cwd], projectGitRepos: [true], worktreeMode: 'sideBySide' as const, maxThreads: null, slowNearLimit: false, slowNearLimitPercent: 75, pauseNearLimit: false, pauseNearLimitPercent: 90, harnessMcp: true, agentMessaging: false }
      const bot = normalizeBot({ ...b, ...place, createdAt: now - 86_400_000, mode: b.mode ?? AUTO_MODE })
      this.bots.set(b.id, b.kind === 'group' ? bot : { ...bot, sandbox: demoSandbox(bot) })
    }
    for (const s of computer.entries) this.add({ botId: s.botId, kind: s.kind, data: s.data }, s.id, now - s.at * 60_000, false)
    this.seedThreads(computer.threads ?? [], now)
    for (const b of this.bots.values()) {
      this.refreshPreview(b)
      b.rev = ++this.rev
    }
  }

  /** Each seeded thread as a task of its bot's box, its transcript under the thread's id. */
  private seedThreads(threads: story.SeedThread[], now: number) {
    for (const t of threads) {
      const bot = this.bots.get(t.botId)
      if (!bot) continue
      const startedAt = now - t.at * 60_000
      const [task] = normalizeWork([{
        id: `task-${t.id}`, title: t.title, status: t.status, thread: t.id, createdAt: startedAt, startedAt, endedAt: t.ran ? startedAt + t.ran * 60_000 : null,
        result: t.result ?? '', talk: t.origin === 'user' || Boolean(t.routine), source: t.routine ? { kind: 'routine', id: t.routine } : null, origin: t.origin, dot: t.dot ?? null,
        ...(t.later ? { later: t.later.length } : {}),
        ...(t.plan ? { kind: 'plan', hold: 'sandbox', seat: false, planDoc: { version: 1, title: t.plan.title, savedAt: startedAt + 60_000 }, ...(t.status === 'done' ? { planOpen: true } : {}) } : {}),
        ...t.row,
      }])
      // Its one turn, or what that left in the background, runs since the task began.
      if (task) bot.work = [...bot.work, isLive(task) ? { ...task, activeSince: startedAt } : task]
      const [first] = t.said
      this.words.set(`task-${t.id}`, {
        title: t.title, by: t.routine ? 'routine' : t.origin, name: null, at: startedAt, brief: first && 'text' in first && first.kind === 'user' ? first.text : t.title,
        later: (t.later ?? []).map(({ by, after, text }) => ({ by, name: null, at: startedAt + after * 60_000, text })),
      })
      if (t.plan) this.plans.set(`task-${t.id}`, { ...t.plan, savedAt: startedAt + 60_000 })
      t.said.forEach(({ kind, ...line }, at) => {
        const time = startedAt + at * 60_000
        this.threadEntries.push({ id: `${t.id}-${at}`, botId: t.id, kind, data: 'text' in line ? { text: line.text, ...(kind === 'agent' ? { final: true } : { from: at === 0 && !t.plan ? 'host' : undefined }) } : { style: 'info', text: '', ...line }, seq: ++this.seq, rev: ++this.rev, turn: 1, createdAt: time, updatedAt: time })
      })
    }
  }

  get hostId() {
    return `${this.computer.id}-host`
  }

  // MARK: events

  /** `GET /events?since=`: hello, everything after `since` in rev order, then live events. */
  subscribe(since: number, onData: (line: string) => void) {
    const catchUp: { rev: number; line: object }[] = [
      ...[...this.bots.values()].filter((b) => b.rev > since).map((b) => ({ rev: b.rev, line: { type: 'bot', rev: b.rev, bot: this.botJSON(b) } })),
      ...this.entries.filter((e) => e.rev > since).map((e) => ({ rev: e.rev, line: { type: 'entry', rev: e.rev, entry: e } })),
    ].sort((a, b) => a.rev - b.rev)
    const hello = { type: 'hello', hostId: this.hostId, computerId: this.computer.id, rev: this.rev, usage: story.usage(Date.now()), screen: null, network: this.network.current, ...this.more?.hello }
    let open = true
    const listener = (line: string) => open && onData(line)
    setTimeout(() => {
      if (!open) return
      for (const item of [{ line: hello }, ...catchUp]) onData(JSON.stringify(item.line))
      this.listeners.add(listener)
    }, 0)
    return () => {
      open = false
      this.listeners.delete(listener)
    }
  }

  private emit(event: object) {
    const line = JSON.stringify(event)
    for (const l of this.listeners) l(line)
  }

  private emitBot(bot: Bot) {
    bot.rev = ++this.rev
    this.emit({ type: 'bot', rev: bot.rev, bot: this.botJSON(bot) })
    // A group shows its busy member's status: it changes with them.
    if (bot.kind !== 'group') for (const g of this.bots.values()) if (g.kind === 'group' && g.members.includes(bot.id)) this.emitBot(g)
  }

  private emitEntry(e: Entry) {
    e.rev = ++this.rev
    e.updatedAt = Date.now()
    this.emit({ type: 'entry', rev: e.rev, entry: e })
  }

  /** The host's `bot_json` (`maxThreads` as it sends it): a group is busy while one of its members works in it. */
  private botJSON(b: Bot) {
    const waiting = this.waitingCards(b.id)
    // The chat's one dot: amber while a card waits, else the ink while something is unread.
    const dot: Bot['dot'] = waiting > 0 ? 'needsYou' : b.unread > waiting ? 'unread' : null
    const chat = { ...b, maxThreads: wireMaxThreads(b.maxThreads), waiting, dot }
    if (b.kind !== 'group') return chat
    const busy = b.members.map((m) => this.bots.get(m)).find((m) => m && m.status !== 'idle' && m.workingChat === b.id)
    return busy
      ? { ...chat, status: busy.status, activity: busy.activity, startedAt: busy.startedAt, workingChat: b.id }
      : chat
  }

  /** The cards in a chat still waiting on the user (the host's `WAITING_CARD`): its badge counts them until they're
   *  answered. */
  private waitingCards(chat: string) {
    const waits = (e: Entry) => ((e.kind === 'permission' || !!e.data.decision) && e.data.status === 'pending') || e.data.connectionRequest?.status === 'pending'
    return this.entries.filter((e) => e.botId === chat && waits(e)).length
  }

  // MARK: entries

  private add(e: Pick<Entry, 'botId' | 'kind' | 'data'>, id: string = crypto.randomUUID(), at = Date.now(), emit = true) {
    const entry: Entry = { ...e, id, seq: ++this.seq, rev: ++this.rev, turn: 1, createdAt: at, updatedAt: at }
    this.entries.push(entry)
    if (emit) {
      this.emit({ type: 'entry', rev: entry.rev, entry })
      const bot = this.bots.get(entry.botId)
      if (bot && isChat(entry)) {
        this.refreshPreview(bot)
        if (entry.kind !== 'user') bot.unread++
        this.emitBot(bot)
      }
    }
    return entry
  }

  private refreshPreview(b: Bot) {
    const last = this.entries.filter((e) => e.botId === b.id && (e.kind === 'user' || (e.kind === 'agent' && e.data.final))).at(-1)
    if (!last) return
    const text = last.data.text ?? ''
    b.lastAt = last.createdAt
    b.lastMine = last.kind === 'user'
    b.lastMessage = last.kind === 'user' ? `You: ${text}` : b.kind === 'group' ? `${this.bots.get(last.data.author ?? '')?.name ?? 'A bot'}: ${text}` : text
  }

  // MARK: turns

  private setStatus(botId: string, status: string, activity = '', chat: string | null = null) {
    const bot = this.bots.get(botId)
    if (!bot) return
    Object.assign(bot, { status, activity, startedAt: status === 'idle' ? null : Date.now(), workingChat: chat })
    this.emitBot(bot)
  }

  private pending(botId: string) {
    return this.entries.find((e) => e.kind === 'permission' && e.data.author === botId && e.data.status === 'pending') ?? null
  }

  private settle(botId: string) {
    const waiting = this.pending(botId)
    if (waiting) this.setStatus(botId, 'needsYou', `Needs approval: ${waiting.data.title ?? ''}`, waiting.botId)
    else this.setStatus(botId, 'idle')
  }

  /** One bot answers in a chat after a short "Typing…". */
  private async answer(responder: string, chat: string, text: string) {
    const turn = (this.turns.get(responder) ?? 0) + 1
    this.turns.set(responder, turn)
    this.setStatus(responder, 'working', 'Typing…', chat)
    await sleep(TYPING_MS + Math.random() * 600)
    if (this.turns.get(responder) !== turn) return
    this.add({ botId: chat, kind: 'agent', data: { text, final: true, author: responder } })
    this.settle(responder)
  }

  private replyText(botId: string) {
    if (this.pending(botId)) return story.waitingReply
    const pool = this.computer.replies[botId] ?? ['Got it. I\'ll take a look and report back.']
    const i = this.nextReply.get(botId) ?? 0
    this.nextReply.set(botId, i + 1)
    return pool[i % pool.length]!
  }

  private async converse(chat: Bot, text: string, quoted: string | undefined) {
    let responders = [chat.id]
    if (chat.kind === 'group') {
      const members = chat.members.filter((m) => this.bots.has(m))
      const mentioned = members.filter((m) => text.toLowerCase().includes(`@${this.bots.get(m)!.name.toLowerCase()}`))
      // A room turn: who was asked, the bot whose message it replies to, or the first two members.
      responders = mentioned.length ? mentioned : quoted && members.includes(quoted) ? [quoted] : members.slice(0, 2)
    }
    for (const r of responders) await this.answer(r, chat.id, this.replyText(r))
  }

  // MARK: API

  async call(method: string, b: Record<string, unknown>): Promise<unknown> {
    const str = (k: string) => (typeof b[k] === 'string' ? (b[k] as string) : '')
    const answered = this.more?.answer(this.computer, method, b) ?? this.network.call(method, b) ?? this.mcpClients.call(method, b) ?? catalog.call(method, b)
    if (answered) return answered
    switch (method) {
      case 'hello':
        return {
          hostId: this.hostId, computerId: this.computer.id, signKey: '', boxKey: '', cloud: null, name: this.computer.name,
          version: this.version, minApp: this.version, os: 'macos', device: this.computer.device, home: '/Users/demo', projects: true, threadPlace: true, worktreeFill: true, threadFolders: true, unlimitedThreads: true, maxThreadsLimit: MAX_THREADS, botExport: true, planThreads: true, groupsAcross: true, sandbox: { support: 'full' }, rev: this.rev, analytics: this.analytics, threadKeepDays: this.threadKeepDays, botThreadStatus: this.botThreadStatus, autoResend: this.autoResend, browser: { supported: true, setup: { state: 'ready' } },
          urls: [], backends: [
            { id: 'claude', name: 'Claude Code', available: true, installed: true, signedIn: true, agentMcp: true, command: 'claude', installHint: '' },
            { id: 'codex', name: 'Codex', available: true, installed: true, signedIn: true, agentMcp: true, command: 'codex', installHint: '' },
          ],
          ...this.more?.hello,
        }
      case 'accessRequests':
      case 'pairingRequests':
        return { requests: [] }
      case 'agentModels':
        return demoModels(str('backend'))
      case 'cloudStatus':
        return { enabled: false }
      case 'usage':
        return story.usage(Date.now())
      case 'history':
        return { entries: [] }
      case 'send': {
        const chat = this.bots.get(str('botId'))
        if (!chat) throw fail('That bot was deleted.')
        const target = this.entries.find((e) => e.id === str('replyTo') && e.botId === chat.id && isReplyable(e))
        const replyTo = target && quoteOf(target, str('replyPart'))
        const entry = this.add({ botId: chat.id, kind: 'user', data: { text: str('text'), status: 'sent', clientNonce: str('clientNonce'), ...(replyTo ? { replyTo } : {}) } })
        void this.converse(chat, str('text'), replyTo?.author)
        return { entry }
      }
      case 'browserInstall':
      case 'browserDeleteData':
        return {}
      case 'markRead': {
        // A thread's id: its row's dot goes, unless a card in it waits.
        const owner = [...this.bots.values()].find((x) => x.work.some((t) => t.thread === str('botId') && t.dot && t.dot !== 'needsYou'))
        if (owner) {
          owner.work = owner.work.map((t) => (t.thread === str('botId') && t.dot !== 'needsYou' ? { ...t, dot: null } : t))
          this.emitBot(owner)
          return {}
        }
        const bot = this.bots.get(str('botId'))
        const waiting = bot ? this.waitingCards(bot.id) : 0
        if (bot && bot.unread > waiting) {
          bot.unread = waiting
          this.emitBot(bot)
        }
        return {}
      }
      case 'respondPermission':
        return this.respond(str('entryId'), str('optionId') || null)
      case 'react': {
        const e = this.entries.find((x) => x.id === str('entryId'))
        if (!e) throw fail('That message is gone.')
        const reactions = new Set(e.data.reactions ?? [])
        if (!reactions.delete(str('emoji'))) reactions.add(str('emoji'))
        e.data = { ...e.data, reactions: [...reactions] }
        this.emitEntry(e)
        return { entry: e }
      }
      case 'stop': {
        const id = str('botId')
        this.turns.set(id, (this.turns.get(id) ?? 0) + 1)
        this.settle(id)
        return {}
      }
      case 'newSession': {
        const id = str('botId')
        this.turns.set(id, (this.turns.get(id) ?? 0) + 1)
        this.settle(id)
        this.add({ botId: id, kind: 'notice', data: { text: 'New session', newSession: true } })
        return {}
      }
      // The demo's network (`demo/network.ts`): mac-mini lets the bot work in a folder, build-box is away.
      case 'botComputers':
        return {
          inNetwork: true,
          computers: [
            {
              computer: 'mac-mini', computerId: 'demo-mac-mini', network: 'home', online: true, reach: 'ready',
              allowed: { files: true, shell: true, screen: false, sandbox: 'on', folders: ['/Users/demo/projects/site'] },
              pending: null, computerUse: true, sandboxSupport: 'full', sandboxGaps: '', os: 'macos', version: '2.65.0', answeredAt: Date.now(),
              jobs: [{ job: 'demo-job', command: 'npm run dev', cwd: '/Users/demo/projects/site', running: true, started: Date.now() - 7_200_000 }],
            },
            {
              computer: 'build-box', computerId: 'demo-build-box', network: 'home', online: false, reach: 'away',
              allowed: null, pending: null, computerUse: false, os: 'linux', version: '2.65.0',
              answeredAt: Date.now() - 3_600_000, jobs: null,
            },
          ],
        }
      // The demo's bots keep no folder versions: only the chat goes back.
      case 'rewindPoint':
        return { folder: false }
      case 'rewind': {
        const id = str('botId')
        const at = this.entries.find((x) => x.id === str('entryId'))
        if (!at) throw fail('That message is gone.')
        this.turns.set(id, (this.turns.get(id) ?? 0) + 1)
        for (const e of this.entries.filter((x) => x.botId === id && x.seq >= at.seq)) {
          e.data = { ...e.data, removed: true }
          this.emitEntry(e)
        }
        this.settle(id)
        return { text: at.data.text ?? '', removed: 0, folder: 'kept' }
      }
      case 'createBot':
      case 'updateBot':
        // Another computer's bot joins once it's allowed there, which takes a real one.
        if (Array.isArray(b.remoteMembers) && b.remoteMembers.length) throw demoRefusal()
        return { bot: this.saveBot(b as unknown as BotDraft | GroupDraft) }
      case 'reorderBots': {
        ;(b.ids as string[]).forEach((id, position) => {
          const bot = this.bots.get(id)
          if (bot) this.emitBot(Object.assign(bot, { position }))
        })
        return {}
      }
      case 'renameSection': {
        const to = typeof b.to === 'string' ? b.to.trim() || undefined : undefined
        for (const bot of this.bots.values()) if (bot.section === str('from')) this.emitBot(Object.assign(bot, { section: to }))
        return {}
      }
      case 'setLead': {
        const lead = str('botId')
        for (const bot of this.bots.values()) if (bot.lead !== (bot.id === lead)) this.emitBot(Object.assign(bot, { lead: bot.id === lead }))
        return {}
      }
      case 'removeLead': {
        const bot = this.bots.get(str('botId'))
        if (bot?.lead) this.emitBot(Object.assign(bot, { lead: false }))
        return {}
      }
      case 'setProjectSettings': {
        const bot = this.bots.get(str('botId'))
        const settings = bot?.projectSettings
        if (!bot || !settings) throw fail("This bot's default project has no agent settings.")
        const on = b.on === true
        bot.projectSettings = { ...settings, state: on ? 'on' : 'off' }
        for (const e of this.entries) {
          if (e.botId !== bot.id || e.data.projectSettings !== settings.project || e.data.projectSettingsAnswer) continue
          e.data = { ...e.data, projectSettingsAnswer: on ? 'on' : 'off' }
          this.emitEntry(e)
        }
        this.emitBot(bot)
        return { bot: this.botJSON(bot) }
      }
      case 'botSandbox':
      case 'setBotSandbox': {
        const bot = this.bots.get(str('botId'))
        if (!bot?.sandbox) throw fail('This bot has no sandbox setting.')
        if (method === 'setBotSandbox') this.emitBot(Object.assign(bot, { sandbox: changedSandbox(bot.sandbox, b.change as SandboxChange) }))
        return { bot: this.botJSON(bot) }
      }
      case 'deleteBot': {
        const id = str('botId')
        this.bots.delete(id)
        this.emit({ type: 'bot', rev: ++this.rev, bot: { id, rev: this.rev, deleted: true } })
        return {}
      }
      case 'refreshBackends':
        return { backends: ((await this.call('hello', {})) as { backends: unknown }).backends }
      case 'listDirs':
        return { path: '/Users/demo/code', parent: '/Users/demo', isGit: false, dirs: [{ name: 'pace', path: story.cwd, isGit: true }] }
      case 'memory':
        return {
          shared: true, yours: { used: 0, cap: 400 }, bot: { used: 96, cap: 1200 },
          files: { yours: { files: [], folder: '' }, bot: { files: demoNotes(), folder: '' } },
          dreams: [], projectMemory: null, memoryRev: 0,
        }
      // Nothing is shared yet, nothing comes from Claude Code, and editing is the installed app's.
      case 'memoryFile': {
        const content = b.shared === true ? null : DEMO_MEMORY[str('file')] ?? null
        return { file: str('file'), shared: b.shared === true, content, hash: content === null ? null : 'demo', description: null, body: null, path: '', versions: [] }
      }
      case 'memoryImportSources':
        return { sources: [] }
      case 'saveMemoryFile':
      case 'renameMemoryFile':
      case 'deleteMemoryFile':
      case 'restoreMemoryFile':
      case 'importMemory':
        throw demoRefusal()
      case 'routines':
        return { routines: [], runs: [] }
      case 'agentGear':
        return { skills: [], connectors: [], rules: [], plugins: [] }
      case 'credentialLogins':
      case 'composioToolkits':
        return { items: [] }
      case 'devices':
        return { devices: story.devices(this.computer, Date.now()) }
      case 'voiceStatus':
        return { providers: [] }
      case 'composioStatus':
        return { configured: false, keyUrl: '' }
      case 'credentialStatus':
        return { provider: '', onePasswordConnected: false }
      case 'setUsageShown':
      case 'setUsageOrder':
        return story.usage(Date.now())
      case 'setAnalytics':
        this.analytics = b.enabled === true
        return { enabled: this.analytics }
      case 'setThreadKeepDays':
        this.threadKeepDays = typeof b.days === 'number' ? b.days : 0
        return { days: this.threadKeepDays }
      case 'setBotThreadStatus':
        this.botThreadStatus = b.enabled === true
        return { enabled: this.botThreadStatus }
      case 'setAutoResend':
        this.autoResend = b.enabled === true
        return { enabled: this.autoResend }
      case 'threadEntries':
        return { entries: this.threadEntries.filter((e) => e.botId === str('threadId')) }
      case 'readPlan': {
        const plan = this.plans.get(str('taskId'))
        if (!plan) throw fail('no plan saved yet')
        return { version: 1, ...plan, versions: [{ version: 1, title: plan.title, savedAt: plan.savedAt }] }
      }
      case 'taskWords':
        return this.words.get(str('taskId')) ?? { title: '', by: 'bot', name: null, at: null, brief: '', later: [] }
      case 'screenStatus':
        return story.screenStatus
      case 'agentMcp':
        return story.agentMcp(str('backend'), Date.now())
      case 'agentInstall':
        return story.agentInstall(str('backend'))
      case 'refreshThreadPr':
        return { pr: [...this.bots.values()].flatMap((b) => b.work).find((t) => t.thread === str('threadId'))?.pr }
      case 'olderThreads':
        return { threads: [], more: false }
      case 'library':
        return { items: [] }
      case 'workflows':
        return { workflows: [] }
      case 'lastPlainThread':
        return { setup: null }
      case 'track':
        return {}
      // A code no phone can use: the pairing sheet shows what a real one looks like.
      case 'pairing':
        return demoOnly({ pairingUrl: 'https://codync.dev/download', urls: ['192.168.1.24:19222'], expiresAt: Date.now() + 5 * 60_000 })
      // What only the installed app does, where the caller ignores the answer: the notice, and nothing happens.
      case 'installSkill':
      case 'removeSkill':
      case 'removeConnector':
        return demoOnly()
      // What only the installed app does, where the caller reads the answer: the notice, and the caller stops.
      case 'installConnector':
      case 'importConnectors':
      case 'connectorSignIn':
      case 'startThread':
      case 'botTerminal':
      case 'startCall':
        throw demoRefusal()
      default:
        // Logged, so a screen calling a method the demo doesn't answer yet is easy to find.
        console.warn('web demo: no demo answer for', method)
        return demoOnly()
    }
  }

  private async respond(entryId: string, optionId: string | null) {
    const e = this.entries.find((x) => x.id === entryId)
    if (!e || e.data.status !== 'pending') return {}
    const option = e.data.options?.find((o) => o.optionId === optionId)
    const allowed = !!option && option.kind.startsWith('allow')
    e.data = { ...e.data, status: optionId ? 'answered' : 'cancelled', selected: optionId ?? undefined }
    this.emitEntry(e)
    const chat = this.bots.get(e.botId)
    if (chat) this.emitBot(Object.assign(chat, { unread: Math.max(0, chat.unread - 1) }))
    const author = e.data.author ?? e.botId
    void (async () => {
      this.setStatus(author, 'working', allowed ? 'Editing src/pace.js' : 'Typing…', e.botId)
      await sleep(TYPING_MS)
      this.add({ botId: e.botId, kind: 'agent', data: { text: allowed ? story.approvedReply : story.deniedReply, final: true, author } })
      this.settle(author)
    })()
    return {}
  }

  private saveBot(draft: BotDraft | GroupDraft) {
    const existing = draft.id ? this.bots.get(draft.id) : undefined
    const id = existing?.id ?? crypto.randomUUID()
    const base = existing ?? { createdAt: Date.now(), ...('members' in draft ? { cwd: '' } : { ...home(id), worktreeMode: 'sideBySide' as const }) }
    // A bot stays in its own folder: what it works on is in its projects.
    // A draft without the field keeps the stored one; a new bot starts at the host's default.
    const maxThreads = 'members' in draft ? undefined
      : draft.maxThreads !== undefined ? draft.maxThreads
      : existing ? wireMaxThreads(existing.maxThreads) : null
    const brakes = 'members' in draft ? {} : {
      slowNearLimit: draft.slowNearLimit ?? existing?.slowNearLimit ?? false,
      slowNearLimitPercent: draft.slowNearLimitPercent ?? existing?.slowNearLimitPercent ?? 75,
      pauseNearLimit: draft.pauseNearLimit ?? existing?.pauseNearLimit ?? false,
      pauseNearLimitPercent: draft.pauseNearLimitPercent ?? existing?.pauseNearLimitPercent ?? 90,
      harnessMcp: draft.harnessMcp ?? existing?.harnessMcp ?? true,
      agentMessaging: draft.agentMessaging ?? existing?.agentMessaging ?? false,
    }
    // The host merges the limits a draft sends into the saved ones.
    const limits = { ...(existing?.limits ?? defaultLimits()), ...draft.limits }
    const bot = normalizeBot({ ...base, ...(draft as Partial<Bot>), cwd: base.cwd, id, maxThreads, ...brakes, limits })
    if (existing) Object.assign(existing, bot)
    const saved = existing ?? bot
    if (!existing && !('members' in draft)) saved.sandbox = demoSandbox(saved)
    this.bots.set(saved.id, saved)
    this.emitBot(saved)
    return this.botJSON(saved)
  }
}

/** Bot `id`'s own folder, where it lives. */
/** What a demo bot remembers about the work: its `MEMORY.md` and the notes it points at. */
const DEMO_MEMORY: Record<string, string> = {
  'MEMORY.md': `## codync
- Open a pull request into dev; never merge locally → codync/feedback/merge-via-pr.md
- UI changes land in every client together

## General
- Keep designs minimal, and show a concrete example when explaining one
`,
  'codync/feedback/merge-via-pr.md': `---
description: How changes reach dev; read before merging
---

- Open a pull request into dev and let CI run. Why: a local merge skips the checks.
`,
  'projects/release.md': `---
description: Release steps and where the checklist lives
---

- A version bump on main is the only release trigger.
`,
}

function demoNotes() {
  return Object.entries(DEMO_MEMORY).filter(([name]) => name !== 'MEMORY.md').map(([name, content]) => ({
    bot: null, name, hash: 'demo', description: /^description: (.*)$/m.exec(content)?.[1] ?? null, tokens: Math.ceil(content.length / 4), deleted: false, updatedAt: Date.now(),
  }))
}

function home(id: string) {
  return { cwd: `/Users/demo/.codync/bots/${id}/workspace`, managedWorkspace: true }
}

function fail(message: string): CallError {
  return { status: 400, message }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
