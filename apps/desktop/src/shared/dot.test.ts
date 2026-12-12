import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chatDot, clearsOnOpen, parseDot, topDot } from './dot.ts'
import { normalizeBot } from './models.ts'
import { normalizeWork } from './work.ts'

test('one dot of several: amber over coral over the ink, none with none', () => {
  assert.equal(topDot(['unread', 'failed', null]), 'failed')
  assert.equal(topDot(['unread', 'needsYou', 'failed']), 'needsYou')
  assert.equal(topDot([undefined, 'unread']), 'unread')
  assert.equal(topDot([]), null)
  assert.equal(parseDot('sparkle'), null, 'a dot this app does not know reads as none')
  assert.deepEqual([clearsOnOpen('unread'), clearsOnOpen('failed'), clearsOnOpen('needsYou'), clearsOnOpen(null)], [true, true, false, false])
})

test("a chat's dot is the host's, else read from its counts on a host before dots", () => {
  assert.equal(chatDot({ dot: 'unread', unread: 0, waiting: 0 }), 'unread')
  assert.equal(chatDot({ dot: null, unread: 4, waiting: 0 }), null, 'a host with dots that says none means none')
  assert.equal(chatDot({ dot: 'failed' }), null, 'a chat is never coral')
  assert.equal(chatDot({ unread: 3, waiting: 1 }), 'needsYou')
  assert.equal(chatDot({ unread: 2, waiting: 0 }), 'unread')
  assert.equal(chatDot({ unread: 1, waiting: 1 }), 'needsYou')
  assert.equal(chatDot({}), null)
  assert.equal(normalizeBot({ id: 'b', unread: 2 }).dot, 'unread')
  assert.equal(normalizeBot(normalizeBot({ id: 'b', unread: 2, waiting: 2 })).dot, 'needsYou', 'a cached bot keeps its dot')
})

test('only a thread the user started has a dot; a host before dots counts every thread as a bot\'s', () => {
  const [mine, theirs, old] = normalizeWork([
    { id: 'a', status: 'done', origin: 'user', dot: 'unread' },
    { id: 'b', status: 'failed', origin: 'bot', dot: 'failed' },
    { id: 'c', status: 'failed' },
  ])
  assert.deepEqual([mine!.origin, mine!.dot], ['user', 'unread'])
  assert.deepEqual([theirs!.origin, theirs!.dot], ['bot', null])
  assert.deepEqual([old!.origin, old!.dot], ['bot', null])
})

test('amber wins wherever it comes in the list', () => {
  assert.equal(topDot(['needsYou', 'unread']), 'needsYou')
})
