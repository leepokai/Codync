import assert from 'node:assert/strict'
import { test } from 'node:test'
import { inBatches } from './event-batch.ts'

const nextTask = () => new Promise((resolve) => setImmediate(resolve))

test('ten thousand waiting items are handed over in order, in one task', async () => {
  const handled: number[] = []
  const batch = inBatches((n: number) => handled.push(n))
  for (let n = 0; n < 10_000; n++) batch.push(n)
  assert.equal(handled.length, 0)
  await nextTask()
  assert.deepEqual(handled, Array.from({ length: 10_000 }, (_, n) => n))
  batch.close()
})

test('one that fails leaves the rest to the next task', async () => {
  const handled: number[] = []
  const batch = inBatches((n: number) => {
    if (n === 1) throw new Error('bad')
    handled.push(n)
  })
  for (const n of [0, 1, 2]) batch.push(n)
  assert.throws(() => batch.flush())
  assert.deepEqual(handled, [0])
  await nextTask()
  assert.deepEqual(handled, [0, 2])
  batch.close()
})

test('items pushed while handing over are handed over too, and closing stops it', () => {
  const handled: number[] = []
  const batch = inBatches((n: number) => {
    handled.push(n)
    if (n === 0) batch.push(1)
    if (n === 1) batch.close()
  })
  batch.push(0)
  batch.push(2)
  batch.flush()
  assert.deepEqual(handled, [0, 2, 1])
})
