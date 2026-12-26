// Hosts before 2.66.0: goes when MIN_HOST reaches 2.66.0.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { buildChat } from '../renderer/views/chat/chat-items.ts'
import type { ConversationLink, Entry, EntryData } from './models.ts'

const entry = (id: string, kind: Entry['kind'], data: unknown): Entry =>
  ({ id, seq: 1, botId: 'a', rev: 1, kind, turn: 1, data: data as EntryData, createdAt: 0, updatedAt: 0 })

/** A capsule as a 2.64.3 host sends it. */
const sent = (id: string, status: string) =>
  entry(id, 'notice', { text: 'Messaged Owen', style: 'info', conversation: { id: 'c', name: 'Owen', status, incoming: false } })

test('on a 2.64.3 host a talk that still waits stays in the chat, and only those that are over fold', () => {
  const rows = buildChat([sent('1', 'completed'), sent('2', 'cancelled'), sent('3', 'sent'), sent('4', 'queued'), sent('5', 'completed')])
    .filter((item) => item.kind !== 'separator')
  assert.deepEqual(rows.map((item) => [item.kind, 'entries' in item ? item.entries.length : 1]),
    [['talks', 2], ['conversation', 1], ['conversation', 1], ['talks', 1]])
})

test('a page of a 2.64.3 host, whose messages name whom they ask by id, still shows', () => {
  const asks = entry('1', 'agent', { text: 'Which one?', final: true, author: 'a', request: { id: 'r', from: 'a', to: 'b', status: 'sent' } })
  const says = entry('2', 'agent', { text: 'And this.', final: true, author: 'a' })
  const rows = buildChat([asks, says]).filter((item) => item.kind === 'entry')
  assert.deepEqual(rows.map((item) => item.kind === 'entry' && item.groupStart), [true, true])
})

test("a capsule of today is left as it is", () => {
  const now: ConversationLink = { id: 'c', name: 'Owen', state: 'done', work: true }
  const [, row] = buildChat([entry('1', 'notice', { text: '', conversation: now })])
  assert.equal(row?.kind, 'conversation')
})
