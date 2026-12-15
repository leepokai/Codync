import assert from 'node:assert/strict'
import { test } from 'node:test'
import { inBatches } from './event-batch.ts'

// Two timers: the tasks waiting now always run before the second, however slow the computer.
const tasks = async () => {
  for (let round = 0; round < 2; round++) await new Promise((resolve) => setTimeout(resolve, 5))
}

test('items waiting while the window is busy are handed over in one task, in order', async () => {
  const handled: number[] = []
  let draws = 0
  let scheduled = false
  const batch = inBatches((n: number) => {
    handled.push(n)
    if (scheduled) return
    scheduled = true
    queueMicrotask(() => {
      scheduled = false
      draws++
    })
  })
  for (let n = 0; n < 50; n++) setImmediate(() => batch.push(n))
  await tasks()
  assert.deepEqual(handled, Array.from({ length: 50 }, (_, n) => n))
  assert.equal(draws, 1)
  batch.push(50)
  await tasks()
  assert.equal(handled.at(-1), 50)
  assert.equal(draws, 2)
  batch.close()
})

test('one item that fails leaves the ones after it to be handled', async () => {
  const handled: number[] = []
  const batch = inBatches((n: number) => {
    if (n === 1) throw new Error('unreadable')
    handled.push(n)
  })
  for (const n of [0, 1, 2]) batch.push(n)
  assert.throws(() => batch.flush(), /unreadable/)
  await tasks()
  assert.deepEqual(handled, [0, 2])
  batch.close()
})

test('a closed batch hands over nothing more', async () => {
  const handled: number[] = []
  const batch = inBatches((n: number) => handled.push(n))
  batch.push(0)
  batch.close()
  await tasks()
  assert.deepEqual(handled, [])
})
