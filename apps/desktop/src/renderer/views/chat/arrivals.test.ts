import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import { freshArrivals, isMine } from './arrivals.ts'

const row = (id: string, mine = false) => ({ id, mine })

test('while following, every new row pops in', () => {
  const seen = new Set(['a'])
  assert.deepEqual(freshArrivals(seen, [row('a'), row('b'), row('c', true)], true), ['b', 'c'])
})

test('a message sent while scrolled up pops in too: sending brings the chat back down to it', () => {
  const seen = new Set(['a', 'b'])
  assert.deepEqual(freshArrivals(seen, [row('a'), row('b'), row('user-1', true)], false), ['user-1'])
})

test('scrolled up, a reply arriving or earlier messages loading above stay still', () => {
  const seen = new Set(['a', 'b'])
  assert.deepEqual(freshArrivals(seen, [row('u0', true), row('a'), row('b'), row('reply')], false), [])
})

test('a scheduled message enters the transcript once', () => {
  const seen = new Set(['older'])
  const rows = [row('older'), row('scheduled-1', true)]
  assert.deepEqual(freshArrivals(seen, rows, true), ['scheduled-1'], 'the fired row is new, so it pops in')
  assert.deepEqual(freshArrivals(seen, rows, true), [], 'the same id does not pop in again')
})

test("the computer's copy of a sent message keeps its row and doesn't pop in again", () => {
  const seen = new Set(['a'])
  assert.deepEqual(freshArrivals(seen, [row('a'), row('user-1', true)], true), ['user-1'])
  assert.deepEqual(freshArrivals(seen, [row('a'), row('user-1', true)], true), [])
})

test("a brief the computer told a thread is not the reader's own message", () => {
  const user = (data: Record<string, unknown>) => ({ id: 'e1', kind: 'entry' as const, groupStart: true, entry: { kind: 'user', data } as unknown as Entry })
  assert.equal(isMine(user({ text: 'Also the tests' })), true)
  assert.equal(isMine(user({ text: 'Pick it up again', from: 'host' })), false)
})
