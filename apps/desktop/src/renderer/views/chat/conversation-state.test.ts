import assert from 'node:assert/strict'
import { test } from 'node:test'
import { conversationState } from './conversation-state.ts'

test('a request between bots reads as working, waiting for you, or how it ended', () => {
  assert.equal(conversationState('queued', undefined).state, 'Working')
  assert.equal(conversationState('sent', { waiting: 0, status: 'working' }).state, 'Working')
  assert.equal(conversationState('sent', { waiting: 1, status: 'working' }).state, 'Waiting for you')
  assert.equal(conversationState('completed', { waiting: 1, status: 'needsYou' }).state, 'Replied')
  assert.equal(conversationState('failed', undefined).state, "Didn't complete")
  assert.equal(conversationState('cancelled', undefined).state, 'Cancelled')
})
