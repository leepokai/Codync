import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test, type TestContext } from 'node:test'
import type { HostAlert } from '@shared/alerts'
import type { Network } from '@shared/network'
import type { HostEvent, HostTransport } from '../client/host-client'
import { waitingTasks } from '../../shared/test-support/waiting-tasks.ts'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
}, load(url, context, nextLoad) {
  if (url.endsWith('.ts')) return { format: 'module', shortCircuit: true, source: ts.transpileModule(readFileSync(new URL(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText }
  return nextLoad(url, context)
} })

// The window's storage, empty: no cached mirror to load.
const storage = new Map<string, string>()
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => storage.get(k) ?? null, setItem: (k: string, v: string) => void storage.set(k, v), removeItem: (k: string) => void storage.delete(k) },
})

const { BotSync } = await import('./bot-sync.ts')
const { HostClient, parseEvent } = await import('../client/host-client.ts')
const { MIN_HOST } = await import('../../shared/compat.ts')
const { analytics } = await import('./analytics.ts')

/** A store whose host is never reached, and the alerts it passes on. */
function storeWithAlerts() {
  const transport: HostTransport = { call: () => new Promise(() => {}), stream: () => () => {} }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.51.0')
  const passed: HostAlert[] = []
  store.onAlert = (alert) => passed.push(alert)
  // `apply` is the events stream's handler.
  const receive = (event: HostEvent) => (store as unknown as { apply(e: HostEvent): void }).apply(event)
  return { store, passed, receive }
}

const alert = (botId: string): HostAlert => ({ botId, kind: 'done', title: botId, body: 'Finished.' })

test("an alert passes on unless that bot's chat is on screen in a focused window", () => {
  const { store, passed, receive } = storeWithAlerts()
  store.setReading('view', 'open', true)
  receive({ type: 'alert', alert: alert('open') })
  receive({ type: 'alert', alert: alert('other') })
  assert.deepEqual(passed.map((a) => a.botId), ['other'])

  store.setReading('view', 'open', false)
  receive({ type: 'alert', alert: alert('open') })
  assert.deepEqual(passed.map((a) => a.botId), ['other', 'open'])
})

test("a model list the computer read again replaces that login's, and only that login's", () => {
  const { store, receive } = storeWithAlerts()
  const list = (id: string) => ({ models: [{ id, name: id }] })
  store.keepModels('gemini', null, list('flash'))
  store.keepModels('gemini', 'pro-7', list('neon'))
  const event = parseEvent(JSON.stringify({ type: 'models', backend: 'gemini', loginProfile: null, models: list('argon') }))
  assert.ok(event)
  receive(event)
  assert.deepEqual(store.modelsFor('gemini', null), list('argon'))
  assert.deepEqual(store.modelsFor('gemini', 'pro-7'), list('neon'))
  assert.equal(store.modelsFor('codex', null), null)
})

test("a step run on its own is read again on its event, only while its workflow is open", async () => {
  const step = { id: 's1', nodeId: 'a', status: 'done' }
  const asked: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => (method === 'workflowStep' ? (asked.push(body), Promise.resolve({ step })) : new Promise(() => {})),
    stream: () => () => {},
  }
  const { store, receive } = storeWithAlerts()
  const client = new HostClient(transport)
  Object.defineProperty(store, 'live', { get: () => client })
  const event = parseEvent(JSON.stringify({ type: 'workflow', change: 'step', workflowId: 'w1', runId: null, stepId: 's1' }))
  assert.deepEqual(event, { type: 'workflow', change: 'step', workflowId: 'w1', runId: null, stepId: 's1', enabled: undefined })
  store.setWorkflowSession({ id: 'w2', dirty: false, runId: null, followLive: true })
  receive(event)
  await new Promise((resolve) => setTimeout(resolve))
  assert.deepEqual(asked, [])
  store.setWorkflowSession({ id: 'w1', dirty: false, runId: null, followLive: true })
  receive(event)
  await new Promise((resolve) => setTimeout(resolve))
  assert.deepEqual(asked, [{ stepId: 's1' }])
  assert.deepEqual(store.workflowSoloStep, step)
})

test("a botComputers event tells that bot's open Computer tab to read its computers again", () => {
  const { store, receive } = storeWithAlerts()
  const heard: string[] = []
  store.computerWatch.watch('b1', () => heard.push('b1'))
  const event = parseEvent(JSON.stringify({ type: 'botComputers', botId: 'b1' }))
  assert.deepEqual(event, { type: 'botComputers', botId: 'b1' })
  receive(event!)
  receive({ type: 'botComputers', botId: 'b2' })
  assert.deepEqual(heard, ['b1'])
  assert.equal(parseEvent(JSON.stringify({ type: 'botComputers' })), null, 'no bot: passed over')
})

test('a models event without its agent or list is passed over', () => {
  assert.equal(parseEvent(JSON.stringify({ type: 'models', loginProfile: null, models: { models: [] } })), null)
  assert.equal(parseEvent(JSON.stringify({ type: 'models', backend: 'codex', models: {} })), null)
})

/** A store online through `transport`, the `markRead`s it sends, and the bot event of bot `b` with `work`. */
function onlineStore(answer: (method: string) => object | null = () => null) {
  const sent: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => {
      const answered = answer(method)
      if (answered) return Promise.resolve(answered)
      return method === 'markRead' ? (sent.push(body), Promise.resolve({})) : new Promise(() => {})
    },
    stream: () => () => {},
  }
  const { store, passed, receive } = storeWithAlerts()
  const client = new HostClient(transport)
  Object.defineProperty(store, 'live', { get: () => client })
  store.connection = { kind: 'online' }
  const botEvent = (work: unknown[]) => parseEvent(JSON.stringify({ type: 'bot', rev: 1, bot: { id: 'b', unread: 0, waiting: 0, dot: null, work } }))!
  return { store, passed, receive, sent, botEvent }
}

const task = (dot: string | null, status = 'done') => ({ id: 't1', status, thread: 'thread-1', origin: 'user', dot })
const settled = () => new Promise((resolve) => setTimeout(resolve))

test('a thread on screen is read on its new reply, on a white or coral row, never on amber, and its dot goes at once', async () => {
  const { store, receive, sent, botEvent } = onlineStore()
  store.setReading('view', 'thread-1', true)
  await settled()
  assert.deepEqual(sent, [{ botId: 'thread-1' }], 'shown: read')
  receive(botEvent([task('unread')]))
  await settled()
  assert.deepEqual(sent.length, 2, 'a white row is read again')
  assert.equal(store.bots.get('b')?.work[0]?.dot, null, 'and its dot goes before the host says so')
  receive(botEvent([task('needsYou', 'needsYou')]))
  await settled()
  assert.deepEqual(sent.length, 2, 'amber goes only once answered')
  assert.equal(store.bots.get('b')?.work[0]?.dot, 'needsYou')
  receive({ type: 'threadEntry', thread: 'thread-1', entry: { id: 'e1', botId: 'thread-1', kind: 'agent', data: { text: 'Done', final: true }, seq: 1, rev: 2, turn: 1, createdAt: 0, updatedAt: 0 } })
  await settled()
  assert.deepEqual(sent.length, 3, 'a new reply in it is read')
  store.setReading('view', 'thread-1', false)
  receive(botEvent([task('failed', 'failed')]))
  await settled()
  assert.deepEqual(sent.length, 3, 'off screen it stays unread')
})

test("a thread's alert passes on unless that thread is on screen", () => {
  const { store, passed, receive } = storeWithAlerts()
  store.setReading('view', 'thread-1', true)
  receive({ type: 'alert', alert: { ...alert('b'), threadId: 'thread-1' } })
  receive({ type: 'alert', alert: { ...alert('b'), threadId: 'thread-2' } })
  assert.deepEqual(passed.map((a) => a.threadId), ['thread-2'])
})

test('loopback snapshots start together but never overwrite live requests or advance the mirror cursor', async (t) => {
  const calls = new Map<string, (value: unknown) => void>()
  const streams: string[] = []
  const transport: HostTransport = {
    call: (method) => new Promise((resolve) => calls.set(method, resolve)),
    stream: (path, onData) => {
      streams.push(path)
      onData(JSON.stringify({ type: 'accessRequests', requests: [{ id: 'live' }] }))
      return () => {}
    },
  }
  const store = new BotSync({ id: 'local', name: 'Mac', signKey: '', urls: [] }, true, () => transport, MIN_HOST)
  t.after(() => store.retire())
  store.start()
  assert.deepEqual(new Set(calls.keys()), new Set(['hello', 'accessRequests', 'pairingRequests', 'cloudStatus']))
  calls.get('cloudStatus')!({})
  calls.get('accessRequests')!({ requests: [{ id: 'snapshot' }] })
  await waitingTasks()
  assert.deepEqual(store.accessRequests, [])
  calls.get('hello')!({ name: 'Mac', version: MIN_HOST, rev: 99 })
  await waitingTasks()
  assert.deepEqual(streams, [])
  calls.get('pairingRequests')!({ requests: [{ id: 'pair' }] })
  await waitingTasks()
  assert.deepEqual(streams, ['/events?since=0&client=desktop'])
  assert.deepEqual(store.pairingRequests, [{ id: 'pair' }])
  assert.deepEqual(store.accessRequests, [{ id: 'live' }])
})

/** A store on a stream the test feeds, its `hello` answered. */
async function streaming(t: TestContext, catchUp = 0) {
  let data: (event: object, sentAt?: number) => void = () => {}
  let end = () => {}
  const transport: HostTransport = {
    call: (method) => (method === 'hello' ? Promise.resolve({ name: 'Mac', version: MIN_HOST, backends: [] }) : new Promise(() => {})),
    stream: (_path, onData, onEnd) => {
      data = (event, sentAt) => onData(JSON.stringify(event), sentAt === undefined ? undefined : { sentAt, awakeSince: 0 })
      end = () => onEnd(null)
      return () => {}
    },
  }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, false, () => transport, MIN_HOST)
  t.after(() => store.retire())
  store.start()
  await waitingTasks()
  data({ type: 'hello', hostId: 'h1', rev: 0, catchUp })
  await waitingTasks()
  const entry = (n: number) => ({ type: 'entry', entry: { id: `e${n}`, botId: 'b1', seq: n, rev: n, kind: 'assistant', text: `${n}`, data: {} } })
  const hello = () => data({ type: 'hello', hostId: 'h1', rev: 0, catchUp: 0 })
  return { store, send: (n: number, sentAt?: number) => data(entry(n), sentAt), end: () => end(), hello }
}

test('a hello makes every open Computer tab read its computers again: changes while away sent no event', async (t) => {
  const { store, hello } = await streaming(t)
  const heard: string[] = []
  store.computerWatch.watch('b1', () => heard.push('b1'))
  hello()
  await waitingTasks()
  assert.deepEqual(heard, ['b1'])
})

test('messages that came in while the window was busy draw it once, all of them and in order', async (t) => {
  const { store, send } = await streaming(t)
  let draws = 0
  store.subscribe(() => draws++)
  for (let n = 1; n <= 100; n++) setImmediate(() => send(n))
  await waitingTasks()
  assert.deepEqual(store.allEntries('b1').map((e) => e.seq), Array.from({ length: 100 }, (_, i) => i + 1))
  assert.equal(draws, 1)
})

test('a stream that ends hands over what it still had', async (t) => {
  const { store, send, end } = await streaming(t)
  send(1)
  end()
  assert.equal(store.allEntries('b1').length, 1)
})

test('a change that waited over 5 seconds for the window is reported once, when the next one comes in on time', async (t) => {
  const { send } = await streaming(t)
  const reported: unknown[] = []
  analytics.connect((event) => Promise.resolve(void reported.push(event)))
  t.after(() => analytics.connect(null))
  send(1, Date.now() - 1_000)
  send(2, Date.now() - 12_000)
  send(3, Date.now() - 13_000)
  await waitingTasks()
  assert.deepEqual(reported, [])
  send(4, Date.now())
  send(5, Date.now() - 20_000)
  send(6, Date.now())
  await waitingTasks()
  // Sent before the connection's catch-up was taken in: it may have waited behind it.
  assert.deepEqual(reported, [{ event: 'window_fell_behind', seconds: 12, catch_up: true }])
})

test('the catch-up a connection starts with is not reported however long it waited', async (t) => {
  const { send } = await streaming(t, 2)
  const reported: unknown[] = []
  analytics.connect((event) => Promise.resolve(void reported.push(event)))
  t.after(() => analytics.connect(null))
  send(1, Date.now() - 30_000)
  send(2, Date.now() - 30_000)
  send(3, Date.now())
  await waitingTasks()
  assert.deepEqual(reported, [])
})

/** A store whose every events stream the test feeds: the `since` each one asked for, and a way to feed the latest. */
async function restreaming(t: TestContext) {
  const since: number[] = []
  let data: (event: object) => void = () => {}
  const transport: HostTransport = {
    call: (method) => (method === 'hello' ? Promise.resolve({ name: 'Mac', version: MIN_HOST, backends: [] }) : new Promise(() => {})),
    stream: (path, onData) => {
      since.push(Number(new URLSearchParams(path.split('?')[1]).get('since')))
      data = (event) => onData(JSON.stringify(event))
      return () => {}
    },
  }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, false, () => transport, MIN_HOST)
  t.after(() => store.retire())
  store.start()
  await waitingTasks()
  const feed = async (...events: object[]) => {
    for (const event of events) data(event)
    await waitingTasks()
  }
  const bot = { type: 'bot', bot: { id: 'b1', name: 'Bot', rev: 5, work: [] } }
  // A first stream from rev 0 brings a bot at rev 5; the host's resync opens the next one from there.
  await feed({ type: 'hello', hostId: 'h1', rev: 5, catchUp: 0 }, bot, { type: 'resync' })
  return { store, since, feed, bot }
}

for (const [cause, hello] of [['other_host', { hostId: 'h2', rev: 9 }], ['host_rewound', { hostId: 'h1', rev: 2 }]] as const) {
  test(`a mirror that starts over (${cause}) subscribes again from rev 0, so its bots come back (#1391)`, async (t) => {
    const { store, since, feed, bot } = await restreaming(t)
    assert.deepEqual(since, [0, 5])
    await feed({ type: 'hello', ...hello, catchUp: 0 })
    assert.deepEqual(since, [0, 5, 0])
    await feed({ type: 'hello', ...hello, catchUp: 1 }, bot)
    assert.deepEqual(store.roster.map((b) => b.id), ['b1'])
  })
}

test("another computer's group is read again after every catch-up: more may have been said there than it brings", async (t) => {
  const { store, feed } = await restreaming(t)
  await feed({ type: 'hello', hostId: 'h1', rev: 5, catchUp: 1 }, { type: 'bot', bot: { id: 'g', kind: 'group', rev: 6, ownedBy: { computer: 'laptop', reach: 'here', group: 'g1' } } })
  assert.equal(store.reachToRead('g'), 'here')
  assert.equal(store.reachToRead('b1'), null, 'only a group that another computer has')
})

test('a closed stream hands over nothing more, and one that ends on an event that fails still says it ended', async () => {
  let data: (line: string) => void = () => {}
  let end = () => {}
  const client = new HostClient({ call: () => new Promise(() => {}), stream: (_path, onData, onEnd) => {
    data = onData
    end = () => onEnd(null)
    return () => {}
  } })
  const line = JSON.stringify({ type: 'name', name: 'Mac' })
  const handled: string[] = []
  const close = client.events(0, 'desktop', (event) => handled.push(event.type), () => {})
  data(line)
  close()
  await waitingTasks()
  assert.deepEqual(handled, [])
  let ended = false
  client.events(0, 'desktop', () => { throw new Error('unreadable') }, () => { ended = true })
  data(line)
  assert.throws(end, /unreadable/)
  assert.equal(ended, true)
})

test("a conversation's side panel and open artifact are kept as they were left, and go with its deleted bot", () => {
  const { store, receive } = storeWithAlerts()
  const panels = store.sidePanels
  panels.set('a', { open: true, filled: true, artifact: 'report' })
  panels.set('a/thread/t', { open: true })
  panels.set('ab', { open: true })
  panels.set('ab', { open: false })
  assert.deepEqual(['a', 'a/thread/t', 'ab', 'new'].map((id) => [panels.get(id).open, panels.get(id).filled]), [[true, true], [true, false], [false, false], [false, false]])
  assert.deepEqual(['a', 'a/thread/t', 'new'].map((id) => panels.get(id).artifact), ['report', null, null])
  panels.set('ab', { open: true })
  receive({ type: 'botDeleted', id: 'a', rev: 2 })
  assert.deepEqual(['a', 'a/thread/t', 'ab'].map((id) => panels.get(id).open), [false, false, true])
  assert.equal(panels.get('a').artifact, null)
})

const row = (reach: string) => parseEvent(JSON.stringify({ type: 'bot', rev: 1, bot: { id: 'g', kind: 'group', members: ['r'], lastMessage: 'Secret plan', ownedBy: { computer: 'laptop', reach, group: 'g1' } } }))!
const said = (id: string, rev: number, data: object = {}) => parseEvent(JSON.stringify({ type: 'entry', entry: { id, seq: rev, botId: 'g', rev, kind: 'user', turn: 1, data: { text: id, ...data }, createdAt: 0, updatedAt: 0 } }))!

test("what is said in another computer's group is never kept on this device", () => {
  const { store, receive } = storeWithAlerts()
  receive(row('here'))
  receive(said('Secret words', 2))
  assert.equal(store.allEntries('g').length, 1)
  store.saveCache()
  const kept = [...storage.values()].join('')
  assert.ok(kept.includes('laptop') && !kept.includes('Secret'), 'its row, and none of its words')
  storage.clear()
})

test('a computer that is away as the app opens is still known by its name and its bots\' in its networks', () => {
  const mini = { name: 'mini', role: 'owner', me: true, online: true, agents: [{ id: 'scout', name: 'Scout', kind: 'codync', bot: 'b1' }] }
  const book = { name: 'book', role: 'admin', me: false, own: true, online: true, agents: [{ id: 'tests', name: 'Tests', kind: 'codync' }] }
  const home = { id: 'home', key: 'k', name: 'home', computer: 'mini', computers: [mini, book], rules: [{ fromComputer: 'book', fromAgent: '*', toAgent: '*', access: 'allow' }] }
  const known = (networks: Network[] | null) => networks?.map((network) => network.computers.map((computer) => computer.name))
  const { store, receive } = storeWithAlerts()
  assert.equal(known(store.knownNetworks), undefined, 'it never said')
  receive(parseEvent(JSON.stringify({ type: 'network', network: { joined: true, networks: [home] } }))!)
  assert.deepEqual(known(store.knownNetworks), [['mini', 'book']])
  store.saveCache()
  assert.deepEqual(storeWithAlerts().store.knownNetworks, [{ ...home, computers: [mini], rules: [] }], 'who else was there is not kept')
  storage.clear()
})

test("another computer's group is read again once that one is back, and what waits for it stays", async () => {
  let asked = 0
  const entriesOf = (...all: object[]) => all.map((e) => (e as { entry: object }).entry)
  let page = entriesOf(said('new', 7))
  const { store, receive } = onlineStore((method) => (method === 'history' ? (asked++, { entries: page }) : null))
  receive(row('here'))
  receive(said('old', 2))
  await store.readGroup('g')
  assert.equal(asked, 0, 'it has them as they came')
  receive(row('away'))
  // What waits, also when this app was closed as it was written.
  page = entriesOf(said('mine', 3, { status: 'queued', waitsFor: 'laptop' }))
  await store.readGroup('g')
  assert.deepEqual(store.allEntries('g').map((e) => e.id).sort(), ['mine', 'old'])
  page = entriesOf(said('new', 7))
  receive(row('here'))
  await store.readGroup('g')
  await store.readGroup('g')
  assert.equal(asked, 2, 'the rest once it is back, and only once')
  assert.deepEqual(store.allEntries('g').map((e) => e.id).sort(), ['mine', 'new'])
})
