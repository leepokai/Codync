import assert from 'node:assert/strict'
import { test } from 'node:test'
import { FellBehindWatch, type FellBehind } from './fell-behind.ts'

/** A watch on a clock the test moves. */
function watching() {
  let now = 1_000_000
  const watch = new FellBehindWatch(() => now)
  const told: FellBehind[] = []
  const take = (sentAt: number, awakeSince = 0) => {
    const t = watch.take({ sentAt, awakeSince })
    if (t) told.push(t)
  }
  return { watch, told, take, now: () => now, pass: (ms: number) => void (now += ms) }
}

test('a window stalled while changes kept coming is told once it catches up', () => {
  const { told, take, now, pass } = watching()
  const start = now()
  pass(10_000)
  for (let sent = start; sent < start + 5_000; sent += 100) take(sent)
  // Ones sent before the late one was taken in can't tell a stall from a short sleep.
  for (let sent = start + 5_000; sent < now(); sent += 100) take(sent)
  assert.deepEqual(told, [])
  // The first one sent since shows no wake after the late one.
  take(now())
  assert.deepEqual(told, [{ seconds: 10, catchUp: false }])
  take(now())
  assert.equal(told.length, 1)
})

test('ten thousand catch-up events taken in slowly tell nothing', () => {
  const { watch, told, take, now, pass } = watching()
  const opened = now()
  watch.startCatchUp()
  for (let n = 0; n < 10_000; n++) {
    take(opened)
    pass(1)
  }
  watch.endCatchUp()
  take(now())
  assert.deepEqual(told, [])
})

test('a live change that waited behind the catch-up is told as such', () => {
  const { watch, told, take, now, pass } = watching()
  watch.startCatchUp()
  const sent = now()
  pass(8_000)
  watch.endCatchUp()
  take(sent)
  take(now())
  assert.deepEqual(told, [{ seconds: 8, catchUp: true }])
})

test('changes sent before the computer slept tell nothing when it wakes', () => {
  const { told, take, now, pass } = watching()
  const beforeSleep = now()
  pass(3_600_000)
  const woke = now()
  take(beforeSleep)
  take(beforeSleep + 1)
  take(now(), woke)
  assert.deepEqual(told, [])
})

test('a window that fell behind after a wake is still told', () => {
  const { told, take, now, pass } = watching()
  const beforeSleep = now()
  pass(3_600_000)
  const woke = now()
  pass(7_000)
  take(beforeSleep)
  take(woke + 500, woke)
  take(now(), woke)
  assert.deepEqual(told, [{ seconds: 7, catchUp: false }])
})

test('changes sent just before a short sleep tell nothing when it wakes', () => {
  const { told, take, now, pass } = watching()
  const first = now()
  pass(3_000)
  const beforeSleep = now()
  pass(3_000)
  const woke = now()
  // Both were sent before the sleep, so both still carry the old wake.
  take(first)
  take(beforeSleep)
  assert.deepEqual(told, [])
  take(now(), woke)
  assert.deepEqual(told, [])
})
