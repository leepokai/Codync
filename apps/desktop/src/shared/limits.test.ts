import { test } from 'node:test'
import assert from 'node:assert/strict'
import { GROUP, NEAR_USAGE, PAUSE, SESSION_WAKES, SLOW, WITHOUT_YOU, normalizeLimits, shown } from './limits.ts'

test('a host before limits reads null', () => {
  assert.equal(normalizeLimits(undefined), null)
  assert.equal(normalizeLimits('on'), null)
})

test('malformed limits are dropped', () => {
  const raw = { waitingTasks: { on: true, at: 20 }, waitingRequests: { on: true, at: 'x' }, routineQueue: null }
  assert.deepEqual(normalizeLimits(raw), { waitingTasks: { on: true, at: 20 } })
})

test('only the limits the row has are shown', () => {
  assert.deepEqual(shown(WITHOUT_YOU, { waitingTasks: { on: false, at: 20 } }).map((s) => s.key), ['waitingTasks'])
  assert.deepEqual(shown(WITHOUT_YOU, null), [])
})

test('every limit starts on its scale', () => {
  for (const s of [SLOW, PAUSE, SESSION_WAKES, ...NEAR_USAGE, ...WITHOUT_YOU, ...GROUP]) {
    assert.ok(s.default >= s.min && s.default <= s.max && s.default % s.step === 0 && s.min % s.step === 0, s.key)
  }
})

test("an approval card's wait reads as after its minutes", () => {
  const wait = WITHOUT_YOU.find((s) => s.key === 'approvalWait')
  assert.deepEqual([wait?.unit, wait?.label], ['minutes', 'After'])
})
