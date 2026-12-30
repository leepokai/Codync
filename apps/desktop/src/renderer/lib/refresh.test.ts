import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { BotStore } from '../store/bot-store'
import type { HostTransport } from '../client/host-client'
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

const storage = new Map<string, string>()
Object.assign(globalThis, {
  localStorage: { getItem: (key: string) => storage.get(key) ?? null, setItem: (key: string, value: string) => storage.set(key, value), removeItem: (key: string) => storage.delete(key) },
  window: { addEventListener() {}, codync: { appVersion: '2.58.1' } },
})
const { AppModel } = await import('../store/app-model.ts')
const { BotSync } = await import('../store/bot-sync.ts')
const { HostError, LoopbackTransport } = await import('../client/host-client.ts')
const { errorReport } = await import('../../shared/error-report.ts')
const { MIN_HOST } = await import('../../shared/compat.ts')

function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((r) => { resolve = r })
  return { promise, resolve }
}

/** Sends events down a stream, each done once the window took it in. */
const sender = (onData: (line: string) => void) => (event: object) => {
  onData(JSON.stringify(event))
  return waitingTasks()
}

test('refresh is visible immediately, ignores repeat shortcuts, and waits for computers and cloud', async () => {
  const app = new AppModel(false)
  const computer = deferred()
  const cloud = deferred()
  let calls = 0
  app.stores.set('test', { refreshStream: () => { calls++; return computer.promise } } as unknown as BotStore)
  app.cloud.refresh = async () => { await cloud.promise; return true }
  const refreshing = app.refresh()
  assert.equal(app.refreshing, true)
  await app.refresh()
  assert.equal(calls, 1)
  computer.resolve()
  await new Promise((r) => setTimeout(r, 650))
  assert.equal(app.refreshing, true)
  cloud.resolve()
  await refreshing
  assert.equal(app.refreshing, false)
})

test('a failed refresh clears loading, reports the failure and can be retried', async () => {
  const app = new AppModel(false)
  app.stores.set('test', { refreshStream: () => Promise.reject(new Error('Offline')) } as unknown as BotStore)
  await app.refresh()
  assert.equal(app.refreshing, false)
  assert.equal(app.lastError, 'Offline')
  app.stores.clear()
  app.clearErrors()
  await app.refresh()
  assert.equal(app.refreshing, false)
  assert.equal(app.lastError, null)
})

test("a group both computers show is listed once, as its owner has it, and still there with the owner filtered out", () => {
  const app = new AppModel(false)
  const attach = (id: string, bots: { id: string; ownedBy?: { group: string } }[]) => {
    const computer = { id, name: id, signKey: '', urls: [] }
    app.computers.push(computer)
    app.stores.set(id, { computer, roster: bots, bots: new Map(bots.map((bot) => [bot.id, bot])) } as unknown as BotStore)
    return computer
  }
  const desk = attach('desk', [{ id: 'row', ownedBy: { group: 'g' } }, { id: 'r' }])
  attach('laptop', [{ id: 'g' }])
  const ids = (items: { bot: { id: string } }[]) => items.map((item) => item.bot.id)
  assert.deepEqual(ids(app.roster), ['r', 'g'])
  assert.deepEqual(ids(app.botsOf([desk], (store) => store.roster)), ['row', 'r'])
})

function sync(transport: HostTransport) {
  return new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, false, () => transport)
}

test('an already-online computer stays refreshing until the replacement stream answers', async () => {
  let receive!: (line: string) => void
  const ready = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [] }),
    stream: (_path, onData) => { receive = onData; ready.resolve(); return () => {} },
  })
  store.connection = { kind: 'online' }
  let completed = false
  const refresh = store.refreshStream().then(() => { completed = true })
  await ready.promise
  assert.equal(completed, false)
  receive(JSON.stringify({ type: 'usage', usage: { providers: [] } }))
  await refresh
  assert.equal(completed, true)
  store.retire()
})

test('a host failure and a removed computer both release the refresh waiter', async () => {
  const failing = sync({ call: async () => { throw new Error('Unavailable') }, stream: () => () => {} })
  await assert.rejects(failing.refreshStream(), /Unavailable/)
  failing.retire()
  const removed = sync({ call: () => new Promise(() => {}), stream: () => () => {} })
  const refresh = removed.refreshStream()
  removed.retire()
  await refresh
})

test('an unresponsive host cannot leave manual refresh spinning forever', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const store = sync({ call: () => new Promise(() => {}), stream: () => () => {} })
  const refresh = store.refreshStream()
  const rejected = assert.rejects(refresh, /Connection timed out/)
  t.mock.timers.tick(20_000)
  await rejected
  store.retire()
})

test("another device's auto order switch shows here", async () => {
  let send!: (event: object) => Promise<void>
  const ready = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], autoOrder: false }),
    stream: (_path, onData) => { send = sender(onData); ready.resolve(); return () => {} },
  })
  store.start()
  await ready.promise
  assert.equal(store.hello?.autoOrder, false)
  await send({ type: 'autoOrder', enabled: true })
  assert.equal(store.hello?.autoOrder, true)
  store.retire()
})

test("Show bot threads' status switched on another device shows here; a host without the switch hides nothing", async () => {
  let send!: (event: object) => Promise<void>
  const ready = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], botThreadStatus: false }),
    stream: (_path, onData) => { send = sender(onData); ready.resolve(); return () => {} },
  })
  store.start()
  await ready.promise
  assert.equal(store.botThreadStatus, false, 'off by default')
  assert.equal(store.showsBotThreadStatus, false)
  await send({ type: 'botThreadStatus', enabled: true })
  assert.equal(store.showsBotThreadStatus, true)
  await send({ type: 'botThreadStatus', enabled: false })
  assert.equal(store.showsBotThreadStatus, false)
  store.retire()
  const opened = deferred()
  const older = sync({ call: async () => ({ version: '2.58.1', name: 'Old', backends: [] }), stream: () => { opened.resolve(); return () => {} } })
  assert.equal(older.showsBotThreadStatus, false, 'hidden until its hello says')
  older.start()
  await opened.promise
  assert.equal(older.botThreadStatus, undefined, 'no switch to offer')
  assert.equal(older.showsBotThreadStatus, true, 'its threads show as before')
  older.retire()
})

test("another device's choice of when old threads are deleted shows here", async () => {
  let send!: (event: object) => Promise<void>
  const ready = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], threadKeepDays: 0 }),
    stream: (_path, onData) => { send = sender(onData); ready.resolve(); return () => {} },
  })
  store.start()
  await ready.promise
  assert.equal(store.hello?.threadKeepDays, 0)
  store.olderThreads.rows = [{ id: 'a', botId: 'b1' } as (typeof store.olderThreads.rows)[number]]
  await send({ type: 'threadKeepDays', days: 30 })
  assert.equal(store.hello?.threadKeepDays, 30)
  // What the new choice no longer keeps is gone on the computer: the older list loads again, its rows listed meanwhile.
  assert.deepEqual([store.olderThreads.stale, store.olderThreads.started], [true, false])
  // The daily look deleted some under the same choice: listed again too.
  store.olderThreads.stale = false
  store.olderThreads.started = true
  await send({ type: 'threadKeepDays', days: 30 })
  assert.deepEqual([store.olderThreads.stale, store.olderThreads.started], [true, false])
  store.retire()
})

test('a relaunch lists the threads as they last read until the hello and first page come; another computer drops them', async () => {
  storage.delete('codync-mirror-local-test')
  let send!: (event: object) => Promise<void>
  const ready = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], botThreadStatus: true }),
    stream: (_path, onData) => { send = sender(onData); ready.resolve(); return () => {} },
  })
  store.start()
  await ready.promise
  await send({ type: 'hello', hostId: 'h1', rev: 1 })
  const older = { botId: 'b1', id: 'old', title: 'Old', status: 'done', thread: 'th-old', createdAt: 1, startedAt: 1, endedAt: 5, startedBy: { label: 'Claude' } }
  await store.olderThreads.loadNext(async () => ({ threads: [older], more: false }))
  store.saveCache()
  store.retire()

  let relaunched!: (event: object) => Promise<void>
  const opened = deferred()
  const again = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], botThreadStatus: true }),
    stream: (_path, onData) => { relaunched = sender(onData); opened.resolve(); return () => {} },
  })
  assert.equal(again.showsBotThreadStatus, true, 'sorted by the switch as it last read, before any hello')
  assert.deepEqual(again.olderThreads.shown.map((t) => [t.id, t.startedBy]), [['old', 'Claude']])
  assert.equal(again.olderThreads.stale, true)
  again.start()
  await opened.promise
  await relaunched({ type: 'hello', hostId: 'h2', rev: 1 })
  assert.deepEqual(again.olderThreads.shown, [], "another computer's database: its older threads go at once")
  again.retire()
})

test('a computer that turns the channel handshake down shows which side to update', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const cases = [
    // A host from 2.58.1 says its version and the oldest app it takes.
    [{ version: '2.70.0', minApp: '2.70.0' }, { kind: 'updateApp', minimum: '2.70.0' }],
    // One before it says neither: it has no X-Wing channel.
    [{ version: null, minApp: null }, { kind: 'updateHost', version: null, minimum: MIN_HOST }],
  ] as const
  for (const [refusal, mismatch] of cases) {
    const store = sync({ call: async () => { throw new HostError(426, 'Update Codync to connect to this computer.', null, refusal) }, stream: () => () => {} })
    store.start()
    await new Promise((r) => setImmediate(r))
    assert.deepEqual(store.mismatch, mismatch)
    assert.equal(store.hostSupported, false, 'nothing that calls the computer is offered')
    // The notice stands in for the computer's bots, not an offline banner.
    assert.equal(store.connection.kind, 'online')
    store.retire()
  }
})

test('controls that call the computer wait for its hello, and stay away on one that needs an update', async () => {
  const answered = async (version: string) => {
    const store = sync({ call: async () => ({ version, name: 'Test', backends: [] }), stream: () => () => {} })
    assert.equal(store.hostSupported, false, 'no hello yet')
    store.start()
    await new Promise((r) => setImmediate(r))
    const supported = store.hostSupported
    store.retire()
    return supported
  }
  assert.equal(await answered(MIN_HOST), true)
  assert.equal(await answered('2.50.0'), false, 'below MIN_HOST: the update notice shows instead')
})

/**
 * A store over a cache synced under `stamp` (by default, one an older app left): "gone" and "kept" from the
 * computer and a message that didn't send, with each events stream it opens.
 */
function syncOverStaleCache(stamp = 'older/2.0.0', hello: object = {}) {
  const entry = (id: string, seq: number, rev: number, data = {}) => ({ id, seq, botId: 'b1', rev, kind: 'agent', turn: 1, data, createdAt: 1, updatedAt: 1 })
  storage.set('codync-mirror-local-test', JSON.stringify({ stamp, hostId: 'h1', rev: 77, bots: [],
    entries: [entry('gone', 1, 70), entry('kept', 2, 77), entry('local-x', 3, 0, { status: 'failed' })] }))
  const streams: { path: string; send: (event: object) => Promise<void> }[] = []
  let opened = deferred()
  const store = sync({
    call: async () => ({ version: '2.58.1', name: 'Test', backends: [], ...hello }),
    stream: (path, onData) => { streams.push({ path, send: sender(onData) }); opened.resolve(); return () => {} },
  })
  const nextStream = async () => { await opened.promise; opened = deferred(); return streams[streams.length - 1] }
  return { store, nextStream, kept: { type: 'entry', entry: entry('kept', 2, 77) }, ids: () => store.allEntries('b1').map((e) => e.id) }
}

test('an app update keeps the cursor of a copy synced under the same host schema', async () => {
  const { store, nextStream } = syncOverStaleCache('6:schema 8', { version: '2.59.0', schema: 8 })
  store.start()
  assert.match((await nextStream()).path, /since=77&/)
  store.retire()
})

test('a host that sends no schema keeps the cursor only within its version', async () => {
  for (const [stamp, since] of [['6:2.58.1', 77], ['6:2.58.0', 0]] as const) {
    const { store, nextStream } = syncOverStaleCache(stamp)
    store.start()
    assert.match((await nextStream()).path, new RegExp(`since=${since}&`), stamp)
    store.retire()
  }
})

test('a copy made before this mirror format refetches: it lacks a plan\'s sandbox `hold`', async () => {
  const { store, nextStream } = syncOverStaleCache('4:schema 8', { version: '2.64.0', schema: 8 })
  store.start()
  assert.match((await nextStream()).path, /since=0&/)
  store.retire()
})

test('a new host schema refetches', async () => {
  const { store, nextStream } = syncOverStaleCache('6:schema 8', { schema: 9 })
  store.start()
  assert.match((await nextStream()).path, /since=0&/)
  store.retire()
})

test('a cache an older app left refetches underneath the cached chat', async () => {
  const { store, nextStream, kept, ids } = syncOverStaleCache()
  store.start()
  const stream = await nextStream()
  assert.match(stream.path, /since=0&/)
  await stream.send({ type: 'hello', hostId: 'h1', rev: 80, catchUp: 3 })
  await stream.send({ type: 'bot', bot: { id: 'b1', name: 'Bot', rev: 1 } })
  await stream.send(kept)
  assert.deepEqual(ids(), ['gone', 'kept', 'local-x'], 'the chat keeps what it showed until the catch-up has all arrived')
  assert.equal(store.canLoadOlder('b1'), false)
  await stream.send({ type: 'somethingNew' })
  assert.deepEqual(ids(), ['kept', 'local-x'], 'an event this app has no use for counts too')
  assert.equal(store.canLoadOlder('b1'), true)
  store.retire()
})

test('a refetch the link cut short starts over', async () => {
  const { store, nextStream, kept, ids } = syncOverStaleCache()
  const savedStamp = () => { store.saveCache(); return JSON.parse(storage.get('codync-mirror-local-test')!).stamp }
  store.start()
  const first = await nextStream()
  await first.send({ type: 'hello', hostId: 'h1', rev: 80, catchUp: 3 })
  await first.send(kept)
  assert.equal(savedStamp(), '')
  store.restartStream()
  const second = await nextStream()
  assert.match(second.path, /since=0&/)
  assert.deepEqual(ids(), ['gone', 'kept', 'local-x'])
  await second.send({ type: 'hello', hostId: 'h1', rev: 80 })
  assert.deepEqual(ids(), ['local-x'], "a host that doesn't say how long its catch-up is: the held entries go at its hello")
  assert.equal(savedStamp(), '6:2.58.1')
  store.retire()
})

test("an unreadable event fetches everything again; the stream it ended doesn't finish that refetch", async () => {
  const { store, nextStream, ids } = syncOverStaleCache()
  store.start()
  const first = await nextStream()
  await first.send({ type: 'hello', hostId: 'h1', rev: 80, catchUp: 1 })
  await first.send({ type: 'entry' })
  await nextStream()
  assert.deepEqual(ids(), ['gone', 'kept', 'local-x'])
  store.retire()
})

test('a pairing answer the host never got brings the question back', async () => {
  const app = new AppModel(false)
  const store = { isLoopback: true, computer: { id: 'mac' }, pairingRequests: [{ requestId: 'r1' }],
    ready: async () => ({ call: () => Promise.reject(new Error('Offline')) }) } as unknown as BotStore
  app.stores.set('mac', store)
  const [ask] = app.pairingAsks
  const answer = app.decidePairing(ask, true)
  assert.equal(app.pairingAsks.length, 0, 'off the screen at once')
  assert.equal(await answer, false)
  assert.equal(app.lastError, 'Offline')
  assert.equal(app.pairingAsks.length, 1, 'the question comes back')
  app.stores.clear()
})

test('a refused host call reports as HostError with its method and status, never its message', async () => {
  const codync = (globalThis as unknown as { window: { codync: Record<string, unknown> } }).window.codync
  codync.host = { call: async () => { throw { status: 403, message: 'no access to /Users/kevin/secret' } } }
  const error = await new LoopbackTransport('http://127.0.0.1:1', 'token').call('sendMessage', {}, 1000).catch((e: unknown) => e)
  delete codync.host
  const report = errorReport(error, 'desktop-renderer', 'unhandledrejection')
  assert.equal(report.type, 'HostError')
  assert.equal(report.value, 'sendMessage · status 403')
  assert.ok(!JSON.stringify(report).includes('secret'))
  assert.equal(errorReport(new HostError(0, 'offline'), 'desktop-renderer', 'unhandledrejection').value, 'status 0')
})
