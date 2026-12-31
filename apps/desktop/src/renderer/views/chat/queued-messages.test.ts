import assert from 'node:assert/strict'
import { test } from 'node:test'
import { lastQueued, outsideQueue, waitingMessages } from './queued-messages.ts'
import { shownEntries, type Entry, type EntryData } from '../../../shared/models.ts'
import { threadEntries } from '../../../shared/work.ts'

const user = (id: string, status: string, data: EntryData = {}): Entry => ({
  id, seq: 0, botId: 'b', rev: 1, kind: 'user', turn: 1, data: { text: id, status, ...data }, createdAt: 0, updatedAt: 0,
})

test('while the bot works, queued messages leave the chat for the queue, oldest first', () => {
  const entries = [user('sent', 'sent'), user('q1', 'queued'), user('q2', 'queued'), user('local', 'sending'), user('failed', 'failed')]
  assert.deepEqual(waitingMessages(entries, true).map((e) => e.id), ['q1', 'q2'])
  assert.deepEqual(outsideQueue(entries, true).map((e) => e.id), ['sent', 'local', 'failed'])
})

test('an idle bot takes its next message at once: the chat keeps it and the queue stays empty', () => {
  const entries = [user('q', 'queued')]
  assert.deepEqual(waitingMessages(entries, false), [])
  assert.deepEqual(outsideQueue(entries, false).map((e) => e.id), ['q'])
})

test('a message taken back is gone from what the views read, in one array per list', () => {
  const list = [user('removed', 'cancelled', { removed: true }), user('stopped', 'cancelled')]
  assert.deepEqual(shownEntries(list).map((e) => e.id), ['stopped'], 'one Stop dropped still says it wasn’t sent')
  assert.equal(shownEntries(list), shownEntries(list))
})

test('an option pressed on a card is no message until the agent reads it: only the card says it waits', () => {
  const pressed = user('pressed', 'queued', { from: 'decision' })
  const typed = user('typed', 'queued')
  const read = user('read', 'sent', { from: 'decision' })
  assert.deepEqual(shownEntries([pressed, typed, read]).map((e) => e.id), ['typed', 'read'])
  assert.deepEqual(waitingMessages([pressed, typed], true).map((e) => e.id), ['typed'], 'an answer typed is a message of theirs')
  assert.equal(lastQueued([typed, pressed])?.id, 'typed', '↑ in the empty box never brings a pressed option back')
  assert.deepEqual(threadEntries([pressed, read]).rest.map((e) => e.id), ['read'])
})

test("only the user's own queued message comes back to the box, never one a thread was told", () => {
  const app = { mcp: { label: 'Cursor', client: 'c' } }
  assert.equal(lastQueued([user('mine', 'queued'), user('app', 'queued', app), user('chat', 'queued', { from: 'host', relay: true }), user('thread', 'queued', { from: 'host', fromThread: { taskId: 't7', title: 'Refactor auth' } })])?.id, 'mine')
  assert.equal(lastQueued([user('app', 'queued', app)]), undefined)
})

test('what waits for a group on another computer stays above the box, whether or not a bot works', () => {
  const entries = [user('sent', 'sent'), user('waits', 'queued', { waitsFor: 'laptop' }), user('refused', 'failed', { waitsFor: 'laptop', error: 'no' })]
  for (const working of [true, false]) {
    assert.deepEqual(waitingMessages(entries, working).map((e) => e.id), ['waits', 'refused'])
    assert.deepEqual(outsideQueue(entries, working).map((e) => e.id), ['sent'])
  }
})
