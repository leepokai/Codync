import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import ts from 'typescript'
import type { Bot, Entry } from '@shared/models'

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

const mirrorCache = () => import('./mirror-cache.ts')
type WriteMirrorCache = (typeof import('./mirror-cache.ts'))['writeMirrorCache']

const entry = (id: string, botId: string, text = '', status?: string): Entry => ({
  id, seq: 0, botId, rev: 0, kind: 'user', turn: 0,
  data: { text, ...(status ? { status } : {}) }, createdAt: 0, updatedAt: 0,
})

const bot = (id: string, ownedBy?: { group: string }) => ({ id, name: id, ownedBy } as Bot)
const jsonSize = (entries: Entry[]) => entries.reduce((size, e) => size + JSON.stringify(e).length, 0) + Math.max(0, entries.length - 1)

test('the cache keeps a contiguous newest tail of every bot, giving small entries room past an oversized one', async () => {
  const { cappedCacheEntries } = await mirrorCache()
  const hugeOld = entry('huge-old', 'b1', 'h'.repeat(700))
  const hugeNew = entry('huge-new', 'b1', 'h'.repeat(700))
  const smallOld = entry('small-old', 'b2', 's'.repeat(20))
  const smallMid = entry('small-mid', 'b2', 's'.repeat(20))
  const smallNew = entry('small-new', 'b2', 's'.repeat(20))
  const entries = new Map([
    ['b1', [hugeOld, hugeNew]],
    ['b2', [smallOld, smallMid, smallNew]],
  ])
  const bots = new Map([[ 'b1', bot('b1') ], [ 'b2', bot('b2') ]])
  const wanted = [hugeNew, smallMid, smallNew]
  const kept = cappedCacheEntries(entries, bots, jsonSize(wanted))
  assert.deepEqual(kept.map((e) => e.id), ['huge-new', 'small-mid', 'small-new'])
  assert.ok(jsonSize(kept) <= jsonSize(wanted))
})


test('when only one bot fits, the bot with the newest entry keeps it', async () => {
  const { cappedCacheEntries } = await mirrorCache()
  const older = { ...entry('older', 'b1', 'x'), seq: 1 }
  const newer = { ...entry('newer', 'b2', 'x'), seq: 2 }
  const entries = new Map([[ 'b1', [older] ], [ 'b2', [newer] ]])
  const bots = new Map([[ 'b1', bot('b1') ], [ 'b2', bot('b2') ]])
  assert.deepEqual(cappedCacheEntries(entries, bots, jsonSize([newer])).map((e) => e.id), ['newer'])
})

test("another computer's group entries stay out while its unsent local messages are kept past the budget", async () => {
  const { cappedCacheEntries } = await mirrorCache()
  const hostEntry = entry('host', 'b1', 'sent')
  const failed = entry('local-unsent', 'b1', 'copy this before clearing', 'failed')
  const entries = new Map([[ 'b1', [hostEntry, failed] ]])
  const bots = new Map([[ 'b1', bot('b1', { group: 'g' }) ]])
  assert.deepEqual(cappedCacheEntries(entries, bots, 1_000_000).map((e) => e.id), ['local-unsent'])
  assert.deepEqual(cappedCacheEntries(entries, bots, 0).map((e) => e.id), ['local-unsent'])
})

function memoryStorage(rejectOver = Number.POSITIVE_INFINITY) {
  const data = new Map<string, string>()
  return {
    data,
    get length() { return data.size },
    key: (index: number) => [...data.keys()][index] ?? null,
    getItem: (key: string) => data.get(key) ?? null,
    removeItem: (key: string) => void data.delete(key),
    setItem(key: string, value: string) {
      if (value.length > rejectOver) throw new DOMException('quota', 'QuotaExceededError')
      data.set(key, value)
    },
  }
}


const writeOutcome = async (...args: Parameters<WriteMirrorCache>) => (await mirrorCache()).writeMirrorCache(...args).outcome

const cacheWithoutEntries = { stamp: 'stamp', hostId: 'host', rev: 8, bots: [], botThreadStatus: true, olderThreads: [] }


test('the first mirror write drops an oversized cache copy no app can read', async () => {
  const storage = memoryStorage()
  storage.data.set('codync-mirror-local-stale', `not json${'x'.repeat(2_000_000)}`)
  storage.data.set('codync-mirror-local-shape', JSON.stringify({ unexpected: 'x'.repeat(2_000_000) }))
  assert.equal(await writeOutcome(storage, 'codync-mirror-local-test', cacheWithoutEntries, new Map(), new Map()), 'saved')
  assert.equal(storage.data.has('codync-mirror-local-stale'), false)
  assert.equal(storage.data.has('codync-mirror-local-shape'), false)
})

test('the first mirror write bounds an oversized cache no active computer saves anymore', async () => {
  const storage = memoryStorage()
  const staleEntries = Array.from({ length: 20 }, (_, i) => entry(`stale-${i}`, 'old-bot', 'x'.repeat(100_000)))
  const failed = entry('local-unsent', 'old-bot', 'not yet on the computer', 'failed')
  const staleBots = [{ id: 'old-bot', name: 'Old bot' }]
  storage.data.set('codync-mirror-local-stale', JSON.stringify({
    ...cacheWithoutEntries,
    bots: staleBots,
    entries: [...staleEntries, failed],
  }))
  const before = storage.data.get('codync-mirror-local-stale')!.length
  assert.equal(await writeOutcome(storage, 'codync-mirror-local-test', cacheWithoutEntries, new Map(), new Map()), 'saved')
  const saved = storage.data.get('codync-mirror-local-stale')!
  assert.ok(saved.length < 1_500_000, `stale mirror length ${saved.length}, before ${before}`)
  const parsed = JSON.parse(saved) as { entries: Entry[]; rev: number }
  assert.equal(parsed.rev, 8)
  assert.ok(parsed.entries.some((e) => e.id === 'local-unsent'))
})

test('a cache write refused by the storage quota retries smaller and keeps unsent local messages', async () => {
  const storage = memoryStorage(1_400)
  const entries = new Map([[ 'b1', [
    ...Array.from({ length: 8 }, (_, i) => entry(`host-${i}`, 'b1', 'x'.repeat(300))),
    entry('local-unsent', 'b1', 'do not lose me', 'failed'),
  ] ]])
  const bots = new Map([[ 'b1', bot('b1') ]])
  assert.equal(await writeOutcome(storage, 'codync-mirror-local-test', cacheWithoutEntries, entries, bots), 'saved')
  const saved = storage.data.get('codync-mirror-local-test')!
  assert.ok(saved.length <= 1_400)
  const parsed = JSON.parse(saved) as { entries: Entry[] }
  assert.ok(parsed.entries.length < 9)
  assert.ok(parsed.entries.some((e) => e.id === 'local-unsent'))
})

test('mirror cache keys share the storage budget instead of each taking all of it', async () => {
  const entries = new Map([[ 'b1', Array.from({ length: 30 }, (_, i) => entry(`host-${i}`, 'b1', 'x'.repeat(50_000))) ]])
  const bots = new Map([[ 'b1', bot('b1') ]])
  const alone = memoryStorage()
  assert.equal(await writeOutcome(alone, 'codync-mirror-local-test', cacheWithoutEntries, entries, bots), 'saved')
  const shared = memoryStorage()
  for (let i = 0; i < 4; i++) shared.data.set(`codync-mirror-local-other-${i}`, '{}')
  assert.equal(await writeOutcome(shared, 'codync-mirror-local-test', cacheWithoutEntries, entries, bots), 'saved')
  assert.ok(shared.data.get('codync-mirror-local-test')!.length < alone.data.get('codync-mirror-local-test')!.length)
})


test('a mirror that joined later shrinks the one written while it was alone', async () => {
  const storage = memoryStorage()
  const largeEntries = new Map([[ 'b1', Array.from({ length: 8 }, (_, i) => entry(`large-${i}`, 'b1', 'x'.repeat(300_000))) ]])
  const bots = new Map([[ 'b1', bot('b1') ]])
  assert.equal(await writeOutcome(storage, 'codync-mirror-local-first', cacheWithoutEntries, largeEntries, bots), 'saved')
  const before = storage.data.get('codync-mirror-local-first')!.length
  assert.ok(before > 1_500_000, `first mirror length ${before}`)

  const smallEntries = new Map([[ 'b2', [entry('small', 'b2', 'x') ]]])
  const smallBots = new Map([[ 'b2', bot('b2') ]])
  assert.equal(await writeOutcome(storage, 'codync-mirror-local-second', cacheWithoutEntries, smallEntries, smallBots), 'saved')
  assert.ok(storage.data.get('codync-mirror-local-first')!.length <= 1_500_000)
  assert.ok(storage.data.get('codync-mirror-local-second')!.length <= 1_500_000)
})

test('a computer store saves its mirror through the shared cap', async () => {
  const storage = memoryStorage()
  for (let i = 0; i < 4; i++) storage.data.set(`codync-mirror-local-other-${i}`, '{}')
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    store.bots.set('b1', bot('b1'))
    store.entries.set('b1', Array.from({ length: 10 }, (_, i) => entry(`host-${i}`, 'b1', 'x'.repeat(100_000))))
    store.saveCache()
    const saved = storage.data.get('codync-mirror-local-test')!
    assert.ok(saved.length < 700_000, `saved mirror length ${saved.length}`)
    assert.ok((JSON.parse(saved) as { entries: Entry[] }).entries.length < 10)
  } finally {
    store.retire()
  }
})


test('a bot whose entries all fit is not marked as capped history', async () => {
  const storage = memoryStorage()
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    store.bots.set('b1', bot('b1'))
    store.entries.set('b1', [{ ...entry('host-1', 'b1', 'small'), seq: 1 }])
    store.saveCache()
    const saved = JSON.parse(storage.data.get('codync-mirror-local-test')!) as { historyBots?: string[] }
    assert.equal(saved.historyBots?.includes('b1') ?? false, false)
  } finally {
    store.retire()
  }
})

test('a bot whose entries do not fit is marked as capped history', async () => {
  const storage = memoryStorage()
  for (let i = 0; i < 4; i++) storage.data.set(`codync-mirror-local-other-${i}`, '{}')
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    store.bots.set('b1', bot('b1'))
    store.entries.set('b1', [{ ...entry('host-1', 'b1', 'x'.repeat(700_000)), seq: 1 }])
    store.saveCache()
    const saved = JSON.parse(storage.data.get('codync-mirror-local-test')!) as { entries: Entry[]; historyBots?: string[] }
    assert.equal(saved.entries.some((e) => e.id === 'host-1'), false)
    assert.equal(saved.historyBots?.includes('b1'), true)
  } finally {
    store.retire()
  }
})

test('a capped-out bot can still page its history after a relaunch', async () => {
  const storage = memoryStorage()
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  storage.data.set('codync-mirror-local-test', JSON.stringify({
    ...cacheWithoutEntries,
    bots: [bot('b1')],
    entries: [],
    historyBots: ['b1'],
  }))
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    assert.equal(store.canLoadOlder('b1'), true)
  } finally {
    store.retire()
  }
})



test('a capped history mark does not reopen a history already known complete', async () => {
  const storage = memoryStorage()
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  storage.data.set('codync-mirror-local-test', JSON.stringify({
    ...cacheWithoutEntries,
    bots: [bot('b1')],
    entries: [],
    historyBots: ['b1'],
  }))
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    store.historyComplete.add('b1')
    assert.equal(store.canLoadOlder('b1'), false)
  } finally {
    store.retire()
  }
})

test('a mirror cache failure is reported once across computer mirror instances', async () => {
  const storage = memoryStorage(0)
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  const { BotSync } = await import('./bot-sync.ts')
  const { analytics } = await import('./analytics.ts')
  const sent: unknown[] = []
  analytics.connect(async (event) => { sent.push(event) })
  const transport = { call: async () => ({}), stream: () => () => {} }
  const first = new BotSync({ id: 'quota-repeat', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    first.bots.set('b1', bot('b1'))
    first.entries.set('b1', [entry('host-1', 'b1', 'x')])
    first.saveCache()
    first.retire()
    const second = new BotSync({ id: 'quota-repeat', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
    try {
      second.bots.set('b1', bot('b1'))
      second.entries.set('b1', [entry('host-1', 'b1', 'x')])
      second.saveCache()
      await new Promise((resolve) => setImmediate(resolve))
      const failures = sent.filter((event) => (event as { event?: string }).event === 'mirror_cache_save_failed')
      assert.equal(failures.length, 1)
    } finally {
      second.retire()
    }
  } finally {
    analytics.connect(null)
    first.retire()
  }
})

test('another computer taking over the cache clears capped history marks too', async () => {
  const storage = memoryStorage()
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  storage.data.set('codync-mirror-local-test', JSON.stringify({
    ...cacheWithoutEntries,
    bots: [bot('b1')],
    entries: [],
    historyBots: ['b1'],
  }))
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    ;(store as unknown as { apply(event: object): void }).apply({ type: 'hello', hostId: 'another-host', rev: 1 })
    assert.equal(store.canLoadOlder('b1'), false)
  } finally {
    store.retire()
  }
})

test('a finished refetch clears capped history marks too', async () => {
  const storage = memoryStorage()
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  storage.data.set('codync-mirror-local-test', JSON.stringify({
    ...cacheWithoutEntries,
    bots: [bot('b1')],
    entries: [],
    historyBots: ['b1'],
  }))
  const { BotSync } = await import('./bot-sync.ts')
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    const privateStore = store as unknown as { refetchAll(): void; finishRefetch(): void }
    privateStore.refetchAll()
    privateStore.finishRefetch()
    assert.equal(store.canLoadOlder('b1'), false)
  } finally {
    store.retire()
  }
})

test('a mirror cache the quota still refuses is reported once for that computer', async () => {
  const storage = memoryStorage(0)
  Object.assign(globalThis, {
    localStorage: storage,
    window: { addEventListener() {}, codync: { appVersion: '2.68.0' } },
  })
  const { BotSync } = await import('./bot-sync.ts')
  const { analytics } = await import('./analytics.ts')
  const sent: unknown[] = []
  analytics.connect(async (event) => { sent.push(event) })
  const transport = { call: async () => ({}), stream: () => () => {} }
  const store = new BotSync({ id: 'quota-test', name: 'Test', signKey: '', urls: [] }, true, () => transport, '2.68.0')
  try {
    store.bots.set('b1', bot('b1'))
    store.entries.set('b1', [entry('host-1', 'b1', 'x')])
    store.saveCache()
    store.saveCache()
    await new Promise((resolve) => setImmediate(resolve))
    const failures = sent.filter((event) => (event as { event?: string }).event === 'mirror_cache_save_failed')
    assert.equal(failures.length, 1)
    assert.equal((failures[0] as { error?: string }).error, 'quota')
  } finally {
    analytics.connect(null)
    store.retire()
  }
})
