import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ConversationLink } from '../../../shared/models.ts'
import { conversationSummary } from './conversation-state.ts'

const link = (status: string, incoming = false): ConversationLink => ({ id: 'c', name: 'Dex', status, incoming })

test("a run of requests between bots says which way it went, or how many there were", () => {
  assert.equal(conversationSummary([link('completed')], undefined).lead, 'Messaged')
  assert.equal(conversationSummary([link('completed', true)], undefined).lead, 'Message from')
  assert.equal(conversationSummary([link('completed'), link('completed', true)], undefined).lead, '{count} messages with')
})

test('it shows working and waiting for you while open, a failure after, and nothing once answered', () => {
  assert.equal(conversationSummary([link('queued')], undefined).state, 'Working')
  assert.equal(conversationSummary([link('completed'), link('sent')], { waiting: 0, status: 'working' }).state, 'Working')
  assert.equal(conversationSummary([link('sent')], { waiting: 1, status: 'working' }).state, 'Waiting for you')
  assert.equal(conversationSummary([link('completed')], { waiting: 1, status: 'needsYou' }).state, null)
  assert.equal(conversationSummary([link('completed')], undefined).failed, false)
  assert.equal(conversationSummary([link('failed'), link('completed')], undefined).failed, true)
  assert.equal(conversationSummary([link('cancelled')], undefined).failed, true)
})
