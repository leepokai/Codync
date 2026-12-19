import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Conclusion, ConversationLink, Entry } from '../../../shared/models.ts'
import { capsule, conversationOf, joinsCapsule } from './conversation-state.ts'

const notice = (data: Entry['data']): Entry => ({ id: 'n', seq: 1, botId: 'a', rev: 1, kind: 'notice', turn: 1, data, createdAt: 0, updatedAt: 0 })
const link = (status: string, more: Partial<ConversationLink> = {}) => notice({ conversation: { id: 'c', name: 'Dex', status, ...more } })
const settled = (more: Partial<Conclusion> = {}) => notice({ conclusion: { conversation: 'c', from: 'Dex', text: 'Fine.', level: 'ask', ...more } })
const talk = (waiting: number, level = 'auto') => ({ waiting, conversation: { peer: null, level, threads: [] } })

test('a capsule says which way a conversation went, or how many messages there were', () => {
  assert.equal(capsule([link('completed')], undefined).lead, 'Messaged')
  assert.equal(capsule([link('completed', { incoming: true })], undefined).lead, 'From')
  assert.equal(capsule([link('completed'), link('completed', { incoming: true })], undefined).lead, '{count} messages with')
  assert.equal(capsule([link('sent', { lead: 'asked', incoming: true })], undefined).lead, 'Asked by')
  const answered = capsule([link('completed', { lead: 'asked' })], undefined)
  assert.deepEqual([answered.lead, answered.state], ['Asked', 'Answered'])
})

test('it shows working and waiting for you while open, a failure after, and nothing once answered', () => {
  assert.equal(capsule([link('queued')], undefined).state, 'Working')
  assert.equal(capsule([link('completed'), link('sent')], talk(0)).state, 'Working')
  assert.equal(capsule([link('sent')], talk(1)).state, 'Waiting for you')
  assert.equal(capsule([link('completed')], talk(1)).state, null)
  assert.equal(capsule([link('completed')], undefined).failed, false)
  assert.equal(capsule([link('failed'), link('completed')], undefined).failed, true)
  assert.equal(capsule([link('cancelled')], undefined).state, 'Failed')
})

test('handed out work stands as its task does, whatever came of a question on the way', () => {
  const handed = link('completed', { lead: 'handedOut' })
  const lost = link('failed', { lead: 'asked', incoming: true })
  const { lead, failed, state } = capsule([handed, lost], undefined)
  assert.deepEqual([lead, failed, state], ['Handed out', false, null])
  assert.equal(capsule([link('failed', { lead: 'handedOut' })], undefined).failed, true)
})

test('what a conversation settled on closes its capsule, at the level it was said', () => {
  const done = capsule([link('completed'), settled()], talk(0))
  assert.deepEqual([done.state, done.level, done.conclusion?.text], ['Settled', 'ask', 'Fine.'])
  assert.equal(capsule([link('completed')], talk(0)).level, 'auto', 'else as the conversation is now')
  assert.equal(capsule([settled()], undefined).name, 'Dex')
  assert.equal(joinsCapsule([link('completed')], settled()), true)
  assert.equal(joinsCapsule([link('completed'), settled()], link('sent')), false, 'a later message starts another')
  const alone = settled({ conversation: '' })
  assert.equal(conversationOf(alone), '')
  assert.equal(joinsCapsule([alone], alone), false, 'reports without a conversation never join')
})
