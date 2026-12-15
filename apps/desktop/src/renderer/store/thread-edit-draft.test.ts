import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { RecalledThreadEntry } from '@shared/composer-drafts'
import type { Entry } from '@shared/models'
import { originalDelivery } from './thread-edit-draft.ts'

const origin: RecalledThreadEntry = {
  computerId: 'computer', hostId: 'host', botId: 'bot', taskId: 'task', threadId: 'thread', entryId: 'entry', seq: 12,
}
const message: Entry = {
  id: origin.entryId, botId: origin.threadId, seq: origin.seq, rev: 30, kind: 'user', turn: 1, createdAt: 1, updatedAt: 2,
  data: { status: 'queued', text: 'Same text' },
}

test('only the original queue entry counts as the original delivery', () => {
  assert.equal(originalDelivery([message], origin), 'queued')
  assert.equal(originalDelivery([{ ...message, id: 'other-entry' }], origin), 'absent')
  assert.equal(originalDelivery([{ ...message, botId: 'other-thread' }], origin), 'unconfirmed')
  assert.equal(originalDelivery([{ ...message, seq: origin.seq - 1 }], origin), 'unconfirmed')
  assert.equal(originalDelivery([message, message], origin), 'unconfirmed')
})

test('sent originals block sending and confirmed removals do not', () => {
  assert.equal(originalDelivery([{ ...message, data: { status: 'sent' } }], origin), 'sent')
  assert.equal(originalDelivery([{ ...message, data: {} }], origin), 'sent', 'older hosts omit sent status')
  assert.equal(originalDelivery([{ ...message, data: { status: 'failed' } }], origin), 'unconfirmed')
  assert.equal(originalDelivery([{ ...message, data: { status: 'cancelled', removed: true } }], origin), 'absent')
  assert.equal(originalDelivery([], origin), 'absent')
})
