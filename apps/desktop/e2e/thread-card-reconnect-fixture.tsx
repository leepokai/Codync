import { MIN_HOST } from '../src/shared/compat'
import type { Entry } from '../src/shared/models'
import type { HostTransport } from '../src/renderer/client/host-client'
import { BotStore } from '../src/renderer/store/bot-store'
import { StoreContext } from '../src/renderer/store/context'
import { ThreadChat } from '../src/renderer/views/chat/ThreadChat'
import { mountOverlay } from './overlay'
import '../src/renderer/styles/theme.css'
import '../src/renderer/views/chat/chat.css'

export async function mount() {
  const taskId = 'needs-you-task'
  const card: Entry = { id: 'older-approval', botId: 'fixture-bot', rev: 1, seq: 1, turn: 1,
    kind: 'permission', data: { task: taskId, thread: { id: 'fixture-thread', title: 'Needs you' },
      title: 'Approve the older request', status: 'pending', options: [] },
    createdAt: 1, updatedAt: 1 }
  const recent: Entry = { ...card, id: 'recent', seq: 201, rev: 201, kind: 'agent', data: { text: 'Recent reply' } }
  const reads: ((value: { entries: Entry[] }) => void)[] = []
  let receive!: (line: string) => void
  let end!: Parameters<HostTransport['stream']>[2]
  let opened!: () => void
  const transport: HostTransport = {
    call: async (method) => {
      if (method === 'hello') return { version: MIN_HOST, name: 'Fixture', backends: [] }
      if (method === 'history') return new Promise((resolve) => reads.push(resolve))
      return { entries: [] }
    },
    stream: (_path, onData, onEnd) => { receive = onData; end = onEnd; opened(); return () => {} },
  }
  const store = new BotStore({ id: 'thread-card-reconnect-fixture', name: 'Fixture', signKey: '', urls: [] }, false, () => transport, MIN_HOST)
  const send = (event: object) => receive(JSON.stringify(event))
  await reconnect(2)
  send({ type: 'bot', bot: { id: card.botId, rev: 2, kind: 'agent', name: 'Fixture bot',
    work: [{ id: taskId, title: 'Needs you', status: 'needsYou', thread: 'fixture-thread' }] } })
  send({ type: 'entry', entry: recent })
  const bot = store.bots.get(card.botId)!
  const unmount = mountOverlay('e2e-thread-card-reconnect', <StoreContext.Provider value={store}>
    <ThreadChat bot={bot} task={bot.work[0]!} openChat={() => {}} />
  </StoreContext.Provider>, 'display:grid;')
  return {
    reads: () => reads.length,
    drop: () => end(null),
    answer: (request: number) => reads[request]!({
      entries: [request === 0 ? { ...card, data: { ...card.data, title: 'Abandoned approval' } } : card],
    }),
    reconnect: () => reconnect(1),
    finishReplay: () => send({ type: 'icons', icons: {} }),
    unmount: () => { unmount(); store.retire() },
  }

  async function reconnect(catchUp: number) {
    const subscribed = new Promise<void>((resolve) => { opened = resolve })
    const refreshed = store.refreshStream()
    await subscribed
    send({ type: 'hello', hostId: 'fixture-host', rev: recent.rev, catchUp })
    await refreshed
  }
}
