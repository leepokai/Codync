import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Dot } from '../../shared/dot.ts'
import type { WorkStatus } from '../../shared/work.ts'
import { chatsDot, foldedGroupMark, threadMark, threadsDot } from './notification-dot.ts'

type Row = { task: { status: WorkStatus; origin: 'user' | 'bot'; dot: Dot | null }; shown: boolean }
const mine = (status: WorkStatus, dot: Dot | null = null): Row => ({ task: { status, origin: 'user', dot }, shown: true })
/** A thread a bot started; `shown` while its computer has *Show bot threads' status* on. */
const theirs = (status: WorkStatus, shown = false): Row => ({ task: { status, origin: 'bot', dot: null }, shown })
const heading = (rows: Row[]) => foldedGroupMark(rows)?.mark ?? null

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

test('a thread a bot started shows no mark at all by default', () => {
  for (const status of ['failed', 'stopped', 'done', 'needsYou', 'working', 'waiting'] as const) {
    assert.equal(threadMark(theirs(status)), null, status)
  }
})

test("with Show bot threads' status on, a bot's thread shows its plain mark: coral never dimmed, nothing once done", () => {
  assert.equal(threadMark(theirs('failed', true)), 'failed')
  assert.equal(threadMark(theirs('stopped', true)), 'failed')
  assert.equal(threadMark(theirs('done', true)), null)
  assert.equal(threadMark(theirs('needsYou', true)), 'needsYou')
  assert.equal(threadMark(theirs('working', true)), 'working')
})

test("the Threads rail's dot counts only the threads the user started, the switch on or off", () => {
  assert.equal(threadsDot([theirs('failed'), theirs('needsYou', true)].map((r) => r.task)), null)
  assert.equal(threadsDot([mine('done', 'unread'), mine('failed', 'failed'), theirs('failed', true)].map((r) => r.task)), 'failed')
  assert.equal(threadsDot([mine('done'), mine('failed')].map((r) => r.task)), null, 'none once all is seen')
})

test("a folded heading by default: the user's dots, else their working spinner; nothing from a bot's thread", () => {
  assert.equal(heading([mine('done', 'unread'), theirs('failed')]), 'unread')
  // The bug: a folded group with only a bot's failed run kept a coral dot nobody could clear.
  assert.equal(heading([mine('done'), theirs('failed'), theirs('working')]), null)
  assert.equal(heading([mine('failed'), theirs('working')]), null, "a failure already seen isn't news on the heading")
  assert.equal(heading([theirs('needsYou'), mine('working')]), 'working')
  assert.equal(heading([theirs('done')]), null)
})

test("a folded heading with the switch on also takes the highest status of the bots' threads", () => {
  assert.equal(heading([mine('done'), theirs('working', true)]), 'working')
  assert.equal(heading([theirs('working', true), theirs('failed', true)]), 'failed')
  assert.equal(heading([theirs('failed', true), mine('done', 'unread')]), 'unread', "the user's dots come first")
  const from = theirs('failed', true)
  assert.equal(foldedGroupMark([mine('done'), from])?.from, from, 'it names the row it comes from')
})

test('the bots dot: the highest of their chats', () => {
  assert.equal(chatsDot([{ dot: 'unread' }, { dot: null }, { dot: 'needsYou' }]), 'needsYou')
  assert.equal(chatsDot([{ dot: null }]), null)
})
