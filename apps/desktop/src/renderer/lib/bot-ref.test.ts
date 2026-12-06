import assert from 'node:assert/strict'
import { test } from 'node:test'

import * as libBotRef from './bot-ref.ts'
import * as storeBotRef from '../store/bot-ref.ts'

test('refKey joins computer and bot with a slash', () => {
  assert.equal(libBotRef.refKey({ computerId: 'c1', botId: 'b1' }), 'c1/b1')
  assert.equal(libBotRef.refKey({ computerId: '', botId: '' }), '/')
  assert.equal(libBotRef.refKey({ computerId: 'c1', botId: '' }), 'c1/')
})

test('parseRef splits on the first slash only', () => {
  assert.deepEqual(libBotRef.parseRef('c1/b1'), { computerId: 'c1', botId: 'b1' })
  assert.deepEqual(libBotRef.parseRef('c1/b1/extra'), { computerId: 'c1', botId: 'b1/extra' })
  assert.deepEqual(libBotRef.parseRef('c1//b1'), { computerId: 'c1', botId: '/b1' })
  assert.deepEqual(libBotRef.parseRef('/b1'), { computerId: '', botId: 'b1' })
  assert.deepEqual(libBotRef.parseRef('c1/'), { computerId: 'c1', botId: '' })
  assert.deepEqual(libBotRef.parseRef('/'), { computerId: '', botId: '' })
})

test('parseRef returns null when there is no slash', () => {
  assert.equal(libBotRef.parseRef(''), null)
  assert.equal(libBotRef.parseRef('c1'), null)
})

test('sameRef is false when either side is null', () => {
  const a = { computerId: 'c1', botId: 'b1' }
  assert.equal(libBotRef.sameRef(null, null), false)
  assert.equal(libBotRef.sameRef(a, null), false)
  assert.equal(libBotRef.sameRef(null, a), false)
})

test('sameRef compares both fields', () => {
  const a = { computerId: 'c1', botId: 'b1' }
  assert.equal(libBotRef.sameRef(a, { computerId: 'c1', botId: 'b1' }), true)
  assert.equal(libBotRef.sameRef(a, { computerId: 'c2', botId: 'b1' }), false)
  assert.equal(libBotRef.sameRef(a, { computerId: 'c1', botId: 'b2' }), false)
})

test('store/bot-ref re-exports lib/bot-ref functions unchanged', () => {
  assert.equal(storeBotRef.parseRef, libBotRef.parseRef)
  assert.equal(storeBotRef.refKey, libBotRef.refKey)
  assert.equal(storeBotRef.sameRef, libBotRef.sameRef)
})
