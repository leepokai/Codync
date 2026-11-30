import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Dot } from '../../shared/dot.ts'
import type { WorkStatus } from '../../shared/work.ts'
import { chatsDot, foldedGroupMark, threadMark, threadsDot } from './notification-dot.ts'

const mine = (status: WorkStatus, dot: Dot | null = null) => ({ status, origin: 'user' as const, dot })
const theirs = (status: WorkStatus) => ({ status, origin: 'bot' as const, dot: null })

test("a thread the user started: its mark is its dot while unseen, then done shows nothing and failed dims", () => {
  assert.equal(threadMark(mine('done', 'unread')), 'unread')
  assert.equal(threadMark(mine('done')), null)
  assert.equal(threadMark(mine('failed', 'failed')), 'failed')
  assert.equal(threadMark(mine('failed')), 'failedSeen')
  assert.equal(threadMark(mine('stopped')), 'failedSeen', 'stopping one of its own is no news: dimmed from the start')
  assert.equal(threadMark(mine('needsYou', 'needsYou')), 'needsYou')
  assert.equal(threadMark(mine('working', 'unread')), 'working', 'working stays working')
  assert.equal(threadMark(mine('waiting')), 'waiting')
})

test('a thread a bot started shows its plain mark: coral never dimmed, nothing once done', () => {
  assert.equal(threadMark(theirs('failed')), 'failed')
  assert.equal(threadMark(theirs('stopped')), 'failed')
  assert.equal(threadMark(theirs('done')), null)
  assert.equal(threadMark(theirs('needsYou')), 'needsYou')
  assert.equal(threadMark(theirs('working')), 'working')
})

test("the Threads rail's dot counts only the threads the user started", () => {
  assert.equal(threadsDot([theirs('failed'), theirs('needsYou')]), null)
  assert.equal(threadsDot([mine('done', 'unread'), mine('failed', 'failed'), theirs('failed')]), 'failed')
  assert.equal(threadsDot([mine('done'), mine('failed')]), null, 'none once all is seen')
})

test("a folded group's heading: the highest dot of the user's threads in it, else what failed, else what works", () => {
  assert.equal(foldedGroupMark([mine('done', 'unread'), theirs('failed')]), 'unread')
  assert.equal(foldedGroupMark([mine('done'), theirs('failed'), theirs('working')]), 'failed')
  assert.equal(foldedGroupMark([mine('failed'), theirs('working')]), 'failedSeen')
  assert.equal(foldedGroupMark([theirs('done'), theirs('working')]), 'working')
  assert.equal(foldedGroupMark([theirs('done')]), null)
})

test('the bots dot: the highest of their chats', () => {
  assert.equal(chatsDot([{ dot: 'unread' }, { dot: null }, { dot: 'needsYou' }]), 'needsYou')
  assert.equal(chatsDot([{ dot: null }]), null)
})
