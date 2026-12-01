import assert from 'node:assert/strict'
import test from 'node:test'
import { latestOnly, newestRead, serially } from './latest-only.ts'

/** A send whose calls finish when the test says. */
function controlled() {
  const sent: number[] = []
  const finish: ((failure?: Error) => void)[] = []
  const send = (value: number) => {
    sent.push(value)
    return new Promise<void>((resolve, reject) => finish.push((failure) => (failure ? reject(failure) : resolve())))
  }
  return { sent, finish, send }
}

const turn = () => new Promise((resolve) => setImmediate(resolve))

test('sends one at a time and skips to the latest', async () => {
  const { sent, finish, send } = controlled()
  const order = latestOnly(send)
  const all = [order(1), order(2), order(3)]
  assert.deepEqual(sent, [1])
  finish.shift()?.()
  await turn()
  assert.deepEqual(sent, [1, 3], 'the one in between never goes out')
  finish.shift()?.()
  await Promise.all(all)
})

test('starts again after it finished', async () => {
  const { sent, finish, send } = controlled()
  const order = latestOnly(send)
  const first = order(1)
  finish.shift()?.()
  await first
  const second = order(2)
  assert.deepEqual(sent, [1, 2])
  finish.shift()?.()
  await second
})

test('a failure reaches every caller and drops what was waiting', async () => {
  const { sent, finish, send } = controlled()
  const order = latestOnly(send)
  const all = [order(1), order(2)]
  finish.shift()?.(new Error('refused'))
  for (const call of all) await assert.rejects(call, /refused/)
  assert.deepEqual(sent, [1])
  const next = order(3)
  assert.deepEqual(sent, [1, 3], 'the next call starts again')
  finish.shift()?.()
  await next
})

test('an older read that answers after a newer one gives nothing', async () => {
  const replies: ((value: string) => void)[] = []
  const read = newestRead(() => new Promise<string>((resolve) => replies.push(resolve)))
  const older = read()
  const newer = read()
  replies[1]('after the revoke')
  replies[0]('before the revoke')
  assert.equal(await newer, 'after the revoke')
  assert.equal(await older, undefined)
})

test('changes go one after another in the order they were made', async () => {
  const { sent, finish, send } = controlled()
  const change = serially(send)
  const first = change(1)
  const second = change(2)
  await turn()
  assert.deepEqual(sent, [1], 'the second waits for the first')
  finish[0](new Error('refused'))
  await assert.rejects(first, /refused/)
  await turn()
  assert.deepEqual(sent, [1, 2], 'and goes on after it, failed or not')
  finish[1]()
  await second
})
