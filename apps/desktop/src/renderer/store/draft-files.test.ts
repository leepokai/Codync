import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DraftFiles, indexedDbShelf, type DraftFileShelf, type SavedThreadEdit } from './draft-files.ts'
import type { OutgoingFile } from './outgoing-files.ts'

function shelf(saved: Array<[string, unknown]> = []) {
  const rows = new Map<string, unknown>(saved)
  const disk: DraftFileShelf = {
    load: async () => [...rows],
    put: async (draft, files) => { rows.set(draft, files) },
    delete: async (draft) => { rows.delete(draft) },
    clear: async () => { rows.clear() },
  }
  return { rows, disk }
}

const file = (id: string): OutgoingFile => ({ id, name: `${id}.png`, data: new Uint8Array([1, 2, 3]) })
const savedEdit = (nonce: string, botId: string): SavedThreadEdit => ({
  nonce, text: 'Edited report', files: [file(nonce)], createdAt: 1,
  recalls: [{ botId, taskId: 'task', threadId: 'thread', entryId: 'entry', seq: 1, computerId: 'computer', hostId: 'host' }],
})
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

test('a draft keeps its files across reopening, apart from other drafts', async () => {
  const { rows, disk } = shelf()
  const drafts = new DraftFiles(disk, () => assert.fail('nothing lost'), () => assert.fail('saves'))
  await drafts.ready
  drafts.set('bot', [file('a')])
  drafts.set('bot/artifact/x', [file('b')])
  await settle()
  const reopened = new DraftFiles(disk, () => assert.fail('nothing lost'), () => {})
  await reopened.ready
  assert.deepEqual(reopened.get('bot').map((f) => f.id), ['a'])
  assert.deepEqual(reopened.get('bot/artifact/x').map((f) => f.id), ['b'])
  reopened.set('bot', [])
  await settle()
  assert.equal(rows.has('bot'), false)
  assert.equal(rows.has('bot/artifact/x'), true)
})

test('an unreadable saved file is left out and counted', async () => {
  const { rows, disk } = shelf([['bot', [file('a'), { id: 'b', name: 'b.txt' }]], ['other', 'garbage']])
  let lost = 0
  const drafts = new DraftFiles(disk, (n) => { lost = n }, () => {})
  await drafts.ready
  await settle()
  assert.equal(lost, 2)
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['a'])
  assert.equal(rows.has('other'), false, 'the broken record is cleaned up')
})

test('a shelf that cannot be read reports it, and files added meanwhile stay', async () => {
  let lost: number | null = null
  const drafts = new DraftFiles({ load: () => Promise.reject(new Error('blocked')), put: async () => {}, delete: async () => {}, clear: async () => {} },
    (n) => { lost = n }, () => {})
  drafts.set('bot', [file('a')])
  await drafts.ready
  assert.equal(lost, 0)
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['a'])
})

test('the same IndexedDB shelf can open again after its first open request rejects', async (t) => {
  const scope = '["account","computer"]'
  const range = { lower: [scope], upper: [scope, []] }
  const attachment = file('saved')
  const request = <T>(result: T, error?: DOMException) => {
    const req = { result, error, onsuccess: () => {}, onerror: () => {} }
    queueMicrotask(() => error ? req.onerror() : req.onsuccess())
    return req
  }
  const db = {
    transaction: () => ({
      objectStore: () => ({
        getAllKeys: (within: unknown) => { assert.deepEqual(within, range); return request([[scope, 'bot']]) },
        getAll: (within: unknown) => { assert.deepEqual(within, range); return request([[attachment]]) },
      }),
    }),
  }
  let opens = 0
  const factory = {
    open: () => ++opens === 1 ? request(undefined, new DOMException('open failed', 'UnknownError')) : request(db),
  }
  Object.defineProperty(globalThis, 'indexedDB', { configurable: true, value: factory })
  Object.defineProperty(globalThis, 'IDBKeyRange', { configurable: true, value: {
    bound: (lower: unknown, upper: unknown) => ({ lower, upper }),
  } })
  t.after(() => {
    Reflect.deleteProperty(globalThis, 'indexedDB')
    Reflect.deleteProperty(globalThis, 'IDBKeyRange')
  })

  const disk = indexedDbShelf(scope)!
  await assert.rejects(disk.load(), { name: 'UnknownError' })
  await assert.rejects(disk.put('bot', [file('new')]), { name: 'UnknownError' })
  assert.deepEqual(await disk.load(), [['bot', [attachment]]])
  assert.deepEqual(await disk.load(), [['bot', [attachment]]])
  assert.equal(opens, 2, 'the successful open is reused')
})

test('files added before the saved ones arrive go after them; a deleted bot takes its drafts files', async () => {
  const { rows, disk } = shelf([['bot', [file('saved')]], ['bot/thread/new', [file('t')]], ['other', [file('o')]]])
  const drafts = new DraftFiles(disk, () => {}, () => {})
  drafts.set('bot', [file('new')])
  await drafts.ready
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['saved', 'new'])
  drafts.removeBot('bot')
  await settle()
  assert.deepEqual([...rows.keys()], ['other'])
  assert.equal(drafts.get('bot').length, 0)
})

test('deleting a bot clears its saved recalled edits and leaves other bots’ edit files', async () => {
  const kept = savedEdit('kept', 'bot/other')
  const { rows, disk } = shelf([
    ['/recalled-thread-send/restored', savedEdit('restored', 'bot')],
    ['/recalled-thread-send/kept', kept],
  ])
  const drafts = new DraftFiles(disk, () => assert.fail('valid files'), () => assert.fail('save failed'))
  await drafts.ready
  await drafts.keepThreadEdit('new', savedEdit('new', 'bot'))
  drafts.removeBot('bot')
  await settle()
  assert.deepEqual([...rows], [['/recalled-thread-send/kept', kept]])
})

test('confirmed bot deletion survives failed reads without undoing newer draft files', async () => {
  const key = 'bot/thread/task'
  const kept = savedEdit('kept', 'bot-other')
  const { rows, disk } = shelf([
    ['bot', [file('chat')]],
    [key, [file('thread')]],
    ['/recalled-thread-send/removed', { ...savedEdit('removed', 'bot'), kind: 'moved-recall' }],
    ['bot-other', [file('other')]],
    ['/recalled-thread-send/kept', kept],
  ])
  const load = disk.load
  let reads = 0
  disk.load = async () => {
    if (++reads <= 2) throw new Error('shelf unavailable')
    return load()
  }
  const lost: number[] = []
  const drafts = new DraftFiles(disk, (n) => lost.push(n), () => assert.fail('save failed'))
  drafts.removeBot('bot')
  await drafts.ready
  await drafts.retryLoad(() => true)
  assert.deepEqual(lost, [0, 0])
  assert.equal(rows.size, 5, 'failed reads cannot clear the shelf')

  const retry = drafts.retryLoad(() => true)
  const newer = [file('newer')]
  await drafts.set(key, newer)
  await retry
  assert.deepEqual(drafts.get('bot'), [])
  assert.deepEqual(drafts.get(key), newer)
  assert.deepEqual([...drafts.savedThreadEdits], [['kept', kept]])
  assert.deepEqual([...rows], [[key, newer], ['bot-other', [file('other')]], ['/recalled-thread-send/kept', kept]])
})

test('a retry resolving after retirement cannot erase files or edits from a reopened shelf', async () => {
  const edit = savedEdit('old', 'bot')
  const { rows, disk } = shelf([['bot', [file('old')]], ['/recalled-thread-send/old', edit]])
  const load = disk.load
  let finish!: (rows: Array<[string, unknown]>) => void
  disk.load = async () => { throw new Error('shelf unavailable') }
  const drafts = new DraftFiles(disk, () => {}, () => assert.fail('save failed'))
  await drafts.ready
  drafts.removeBot('bot')
  disk.load = () => new Promise((resolve) => { finish = resolve })
  const retry = drafts.retryLoad(() => true)
  const snapshot = await load()
  drafts.retire()

  disk.load = load
  const reopened = new DraftFiles(disk, () => assert.fail('valid files'), () => assert.fail('save failed'))
  await reopened.ready
  const newer = [file('newer')]
  await reopened.set('bot', newer)
  finish(snapshot)
  await retry
  assert.deepEqual([...rows], [['bot', newer], ['/recalled-thread-send/old', edit]])
  assert.deepEqual([...drafts.savedThreadEdits], [])
})

test('a draft emptied before the saved files arrive stays empty', async () => {
  const { rows, disk } = shelf([['bot', [file('saved')]]])
  const drafts = new DraftFiles(disk, () => {}, () => {})
  drafts.set('bot', [])
  await drafts.ready
  await settle()
  assert.equal(drafts.get('bot').length, 0)
  assert.equal(rows.has('bot'), false)
})

test('a replacement host discards saved files while keeping its own new draft on disk', async () => {
  const { disk, rows } = shelf([['old', [file('stale')]], ['same', [file('previous')]]])
  const previous = new DraftFiles(disk, () => assert.fail('valid files'), () => assert.fail('save failed'))
  const next = shelf()
  const replacement = previous.replacement(next.disk)
  replacement.set('same', [file('fresh')])
  previous.set('late', [file('stale')])
  await replacement.ready
  await settle()
  assert.equal(rows.size, 0)
  assert.deepEqual([...next.rows], [['same', [file('fresh')]]])
  assert.deepEqual(replacement.get('same'), [file('fresh')])
})

test('only the current host reports failures from pending draft reads and writes', async () => {
  const pending: Array<() => void> = []
  const failLater = () => new Promise<never>((_, reject) => { pending.push(() => reject(new Error('shelf unavailable'))) })
  const errors: string[] = []
  const disk = { load: failLater, put: failLater, delete: failLater, clear: async () => {} }
  const drafts = new DraftFiles(disk,
    (lost) => errors.push(`load ${lost}`), () => errors.push('save'))
  drafts.set('bot', [file('old')])
  drafts.set('bot', [])
  const current = drafts.replacement(disk)
  pending.splice(0, 3).forEach((reject) => reject())
  await drafts.ready
  assert.deepEqual(errors, [])
  current.set('bot', [file('new')])
  current.set('bot', [])
  pending.forEach((reject) => reject())
  await current.ready
  assert.deepEqual(errors, ['load 0', 'save', 'save'])
})

test('an old file left behind by a failed cleanup stays out after reopening the replacement host', async () => {
  const old = shelf([['bot', [file('old')]]])
  const current = shelf()
  old.disk.clear = async () => { throw new Error('cleanup failed') }
  const first = new DraftFiles(old.disk, () => {}, () => {})
  await first.ready
  const replacement = first.replacement(current.disk)
  await replacement.ready
  replacement.set('bot', [file('new')])
  await settle()
  const reopened = new DraftFiles(current.disk, () => {}, () => {})
  await reopened.ready
  assert.deepEqual(old.rows.get('bot'), [file('old')])
  assert.deepEqual(reopened.get('bot'), [file('new')])
})
