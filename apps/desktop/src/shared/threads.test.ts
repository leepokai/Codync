import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from './models.ts'
import { isTold, localEntryId, mergeThreadEntries, parseThreadEntry, toldLine, unsentEntries } from './threads.ts'

const entry = (id: string, seq: number, rev: number, text = id): Entry => ({ id, seq, botId: 'thread-1', rev, kind: 'agent', turn: 1, data: { text }, createdAt: 0, updatedAt: 0 })

test('a threadEntry event names its thread and carries one entry', () => {
  const parsed = parseThreadEntry({ type: 'threadEntry', rev: 7, thread: 'thread-1', entry: { id: 'e1', seq: 1, botId: 'thread-1', rev: 7, kind: 'tool', turn: 1 } })
  assert.equal(parsed?.thread, 'thread-1')
  assert.deepEqual(parsed?.entry.data, {}, 'an entry without data still reads')
  assert.equal(parseThreadEntry({ type: 'threadEntry', entry: { id: 'e1' } }), null, 'no thread')
  assert.equal(parseThreadEntry({ type: 'threadEntry', thread: 'thread-1' }), null, 'no entry')
})

test('a thread\'s transcript holds each entry once, the higher rev, oldest first', () => {
  const fetched = [entry('a', 1, 1), entry('b', 2, 2, 'old')]
  const live = mergeThreadEntries(fetched, [entry('c', 3, 5), entry('b', 2, 4, 'new')])
  assert.deepEqual(live.map((e) => [e.id, e.data.text]), [['a', 'a'], ['b', 'new'], ['c', 'c']])
  // A fetch that answers after a live update doesn't undo it.
  assert.equal(mergeThreadEntries(live, [entry('b', 2, 2, 'old')]).find((e) => e.id === 'b')!.data.text, 'new')
  assert.equal(mergeThreadEntries(live, fetched).length, 3)
})

test('what the host told a thread is not the user\'s own message', () => {
  assert.equal(isTold({ ...entry('a', 1, 1), kind: 'user', data: { text: 'brief', from: 'host' } }), true)
  assert.equal(isTold({ ...entry('a', 1, 1), kind: 'user', data: { text: 'typed' } }), false)
  assert.equal(isTold(entry('a', 1, 1)), false)
})

test("a message sent to a thread shows until the host's entry for it is in", () => {
  const local: Entry = { ...entry(localEntryId('n1'), Number.MAX_SAFE_INTEGER, 0, 'hello'), kind: 'user', data: { text: 'hello', status: 'sending', clientNonce: 'n1' } }
  const held = mergeThreadEntries([entry('a', 1, 1)], [local])
  assert.deepEqual(held.map((e) => e.id), ['a', 'local-n1'], 'last, whatever arrives meanwhile')
  // It didn't arrive: the same message, now failed.
  assert.equal(mergeThreadEntries(held, [{ ...local, data: { ...local.data, status: 'failed' } }]).at(-1)!.data.status, 'failed')
  const arrived: Entry = { ...entry('e9', 2, 9, 'hello'), kind: 'user', data: { text: 'hello', status: 'queued', clientNonce: 'n1' } }
  assert.deepEqual(mergeThreadEntries(held, [arrived]).map((e) => e.id), ['a', 'e9'])
  assert.deepEqual(mergeThreadEntries(held, [entry('b', 2, 2)]).map((e) => e.id), ['a', 'b', 'local-n1'], 'another entry leaves it')
})

test('a closed thread keeps only the messages that never reached it', () => {
  const local = (nonce: string, status: string, removed?: boolean): Entry => ({ ...entry(localEntryId(nonce), Number.MAX_SAFE_INTEGER, 0), kind: 'user', data: { text: nonce, status, clientNonce: nonce, removed } })
  const arrived: Entry = { ...entry('e9', 2, 9), kind: 'user', data: { text: 'hello', clientNonce: 'n0' } }
  const held = [entry('a', 1, 1), arrived, local('n1', 'sending'), local('n2', 'failed'), local('n3', 'failed', true)]
  assert.deepEqual(unsentEntries(held).map((e) => e.id), ['local-n1', 'local-n2'], 'the host\'s entries and a deleted one go')
})

test('a removed host row and its older live copy leave the local thread send retryable', () => {
  const local: Entry = { ...entry(localEntryId('n1'), Number.MAX_SAFE_INTEGER, 0), kind: 'user',
    data: { text: 'hello', status: 'failed', clientNonce: 'n1' } }
  const live: Entry = { ...entry('e9', 2, 9), kind: 'user', data: { text: 'hello', clientNonce: 'n1' } }
  const removed: Entry = { ...live, rev: 10, data: { ...live.data, removed: true } }
  assert.deepEqual(mergeThreadEntries([local], [removed]), [removed, local])
  assert.deepEqual(mergeThreadEntries([removed, local], [live]), [removed, local])
  assert.deepEqual(mergeThreadEntries([removed, local], [{ ...live, rev: 11 }]), [{ ...live, rev: 11 }])
})

const same = (s: string) => s
const line = (data: Entry['data']) => toldLine({ ...entry('a', 1, 1), kind: 'user', data: { text: 'hi', ...data } }, same)

test("an outside app's message is a quote, never the user's own", () => {
  const app = { ...entry('a', 1, 1), kind: 'user', data: { text: 'renamed', mcp: { label: 'Cursor', client: 'c' } } }
  assert.equal(isTold(app), true)
})

test('a quote says whose words it is, and that its turn was lowered only when the host says so', () => {
  const from = { taskId: 't7', title: 'Release note' }
  assert.deepEqual(line({ from: 'host', fromThread: { ...from, app: { label: 'Cursor' } }, held: 'ask' }), ["From Cursor's thread Release note", 'Held to Ask for this turn'])
  assert.deepEqual(line({ from: 'host', fromThread: { ...from, app: { label: 'Zed' } } }), ["From Zed's thread Release note"])
  assert.deepEqual(line({ mcp: { label: 'Cursor', client: 'c' }, held: 'auto' }), ['From Cursor', 'Held to Auto for this turn'])
  assert.deepEqual(line({ from: 'host', fromThread: from }), ['From thread Release note'])
  assert.deepEqual(line({ from: 'host', relay: true }), ['From the chat'])
  assert.deepEqual(line({ from: 'host', botReply: true }), ['From another bot'])
  assert.deepEqual(line({ from: 'host' }), [], "the host's own words, a new brief, name nobody")
  // A level this app doesn't know says nothing; the message's own level alone is no lowering.
  assert.deepEqual(line({ mcp: { label: 'Cursor', client: 'c' }, held: 'sometimes' }), ['From Cursor'])
})

test('a title the host hides never shows', () => {
  const hidden = { taskId: 't7', title: 'Cursor thread t7', titleHidden: true }
  assert.deepEqual(line({ from: 'host', fromThread: { ...hidden, app: { label: 'Cursor' } } }), ['From Cursor'])
  assert.deepEqual(line({ from: 'host', fromThread: hidden }), ['From another thread'])
})

test("a message the thread hasn't read says so", () => {
  assert.deepEqual(line({ mcp: { label: 'Cursor', client: 'c' }, status: 'queued' }), ['From Cursor', 'Queued'])
  assert.deepEqual(line({ mcp: { label: 'Cursor', client: 'c' }, status: 'failed' }), ['From Cursor', 'Failed to send'])
})
