import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import { canRewind, refilled, rewindable } from './rewind.ts'

const user = (data: Entry['data']): Entry => ({ id: 'e', botId: 'b', seq: 1, rev: 1, kind: 'user', turn: 1, data, createdAt: 0, updatedAt: 0 }) as Entry

test('only the user own messages that went out can be rewound to, on a host that rewinds', () => {
  assert.equal(rewindable(user({ text: 'hi' })), true)
  assert.equal(rewindable(user({ text: 'hi', status: 'cancelled' })), true, 'a stopped turn is still a point to go back to')
  assert.equal(rewindable(user({ text: 'hi', status: 'queued' })), false)
  assert.equal(rewindable(user({ text: 'brief', from: 'host' })), false)
  assert.equal(rewindable(user({ text: 'hi', removed: true })), false)
  assert.equal(rewindable({ ...user({ text: 'hi' }), kind: 'agent' }), false)
  assert.equal(canRewind('2.57.2'), true)
  assert.equal(canRewind('2.57.0'), false)
  assert.equal(canRewind(undefined), false)
})

test('a rewind puts the message back before an unsent draft, never over it', () => {
  assert.equal(refilled('first', ''), 'first')
  assert.equal(refilled('first', 'half written'), 'first\n\nhalf written')
  assert.equal(refilled('', 'half written'), 'half written')
})
