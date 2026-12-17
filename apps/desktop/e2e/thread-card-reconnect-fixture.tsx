import { MIN_HOST } from '../src/shared/compat'
import type { Bot, Entry } from '../src/shared/models'
import { HostError, type HostTransport } from '../src/renderer/client/host-client'
import { BotStore, threadDraftKey } from '../src/renderer/store/bot-store'
import { StoreContext } from '../src/renderer/store/context'
import { DraftFiles } from '../src/renderer/store/draft-files'
import { ThreadChat } from '../src/renderer/views/chat/ThreadChat'
import { mountOverlay } from './overlay'
import '../src/renderer/styles/theme.css'
import '../src/renderer/views/chat/chat.css'

export async function mount(scenario: 'approval' | 'queuedRemoval' | { draft: string } = 'approval') {
  const taskId = 'needs-you-task'
  const threadId = 'fixture-thread'
  const hostId = 'fixture-host'
  const recoveringDraft = typeof scenario === 'object'
  const computerId = recoveringDraft ? 'thread-draft-recovery-fixture' : 'thread-card-reconnect-fixture'
  const card: Entry = { id: 'older-approval', botId: 'fixture-bot', rev: 1, seq: 1, turn: 1,
    kind: 'permission', data: { task: taskId, thread: { id: threadId, title: 'Needs you' },
      title: 'Approve the older request', status: 'pending', options: [] },
    createdAt: 1, updatedAt: 1 }
  const recent: Entry = { ...card, id: 'recent', seq: 201, rev: 201, kind: 'agent', data: { text: 'Recent reply' } }
  const queued: Entry = { ...recent, id: 'waiting', botId: threadId, seq: 200, rev: 200,
    kind: 'user', data: { text: 'Take back this queued message', status: 'queued' } }
  let removals = 0
  let removalChecks = 0
  let sendCalls = 0
  let offline = false
  const reads: ((value: { entries: Entry[] }) => void)[] = []
  let receive!: (line: string) => void
  let end!: Parameters<HostTransport['stream']>[2]
  let opened!: () => void
  const transport: HostTransport = {
    call: async (method, body) => {
      if (method === 'send' || method === 'sendToExpectedThread') sendCalls++
      if (offline) throw HostError.unreachable()
      if (method === 'hello') return { version: MIN_HOST, name: 'Fixture', backends: [] }
      if (scenario === 'queuedRemoval') {
        if (method === 'unqueue') {
          removals++
          return {}
        }
        if (method === 'threadEntries') return { entries: removals ? [] : [queued] }
        if (method === 'history') {
          const { botId, beforeSeq, limit } = body as { botId?: string; beforeSeq?: number; limit?: number }
          if (botId === queued.botId && beforeSeq === queued.seq + 1 && limit === 1) removalChecks++
          return { entries: [] }
        }
      }
      if (method === 'history') return new Promise((resolve) => reads.push(resolve))
      return { entries: [] }
    },
    stream: (_path, onData, onEnd) => { receive = onData; end = onEnd; opened(); return () => {} },
  }
  const store = new BotStore({ id: computerId, name: 'Fixture', signKey: '', urls: [] }, false, () => transport, MIN_HOST)
  const thread = { botId: card.botId, taskId }
  const draftKey = threadDraftKey(thread)
  const send = (event: object) => receive(JSON.stringify(event))
  let unmount: () => void
  try {
    if (recoveringDraft) {
      const unreadable = async () => { throw new Error('Draft shelf is unreadable') }
      store.draftFiles.retire()
      store.draftFiles = new DraftFiles({ load: unreadable, put: unreadable, delete: unreadable, clear: unreadable }, () => {}, () => {})
      store.composerDrafts.set(draftKey, scenario.draft, { ...thread, computerId, hostId, threadId, entryId: 'recalled', seq: 1 })
      if (!store.composerDrafts.claimEdit(draftKey, 'fixture-edit')) throw new Error('Could not seed the draft claim')
    }
    await reconnect(2)
    send({ type: 'bot', bot: { id: card.botId, rev: 2, kind: 'agent', name: 'Fixture bot',
      work: [{ id: taskId, title: 'Needs you', status: scenario === 'approval' ? 'needsYou' : 'working', thread: threadId, talk: recoveringDraft }] } })
    send({ type: 'entry', entry: recent })
    const bot = await waitForInitialBot()
    unmount = mountOverlay('e2e-thread-card-reconnect', <StoreContext.Provider value={store}>
      <ThreadChat bot={bot} task={bot.work[0]!} openChat={() => {}} />
    </StoreContext.Provider>, 'display:grid;')
  } catch (error) {
    retire()
    throw error
  }
  return {
    reads: () => reads.length,
    removals: () => removals,
    removalChecks: () => removalChecks,
    drop: () => end(null),
    goOffline: () => { offline = true; end(HostError.unreachable()) },
    isOffline: () => store.isOffline,
    sends: () => ({ calls: sendCalls, messages: store.threadEntriesOf(threadId).filter(({ kind }) => kind === 'user').length }),
    answer: (request: number) => reads[request]!({
      entries: [request === 0 ? { ...card, data: { ...card.data, title: 'Abandoned approval' } } : card],
    }),
    reconnect: () => reconnect(1),
    finishReplay: () => send({ type: 'icons', icons: {} }),
    unmount: () => { unmount(); retire() },
  }

  function retire() {
    if (recoveringDraft) store.composerDrafts.remove(draftKey)
    store.retire()
  }

  function waitForInitialBot() {
    return new Promise<Bot>((resolve, reject) => {
      const deadline = AbortSignal.timeout(10_000)
      const cleanup = () => {
        unsubscribe()
        deadline.removeEventListener('abort', fail)
      }
      const fail = () => {
        cleanup()
        reject(new Error('Initial bot and recent entry did not reach the fixture store'))
      }
      const check = () => {
        const bot = store.bots.get(card.botId)
        if (!store.historyStream?.caughtUp || !bot || !store.allEntries(card.botId).some((entry) => entry.id === recent.id)) return
        cleanup()
        resolve(bot)
      }
      const unsubscribe = store.subscribe(check)
      deadline.addEventListener('abort', fail, { once: true })
      check()
    })
  }

  async function reconnect(catchUp: number) {
    const subscribed = new Promise<void>((resolve) => { opened = resolve })
    const refreshed = store.refreshStream()
    await subscribed
    send({ type: 'hello', hostId, rev: recent.rev + removals, catchUp })
    await refreshed
  }
}
