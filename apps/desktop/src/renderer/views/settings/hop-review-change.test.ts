import assert from 'node:assert/strict'
import { test } from 'node:test'

import { errorText } from '../../lib/error-text.ts'
import { changeHopReview } from './hop-review-change.ts'

test('a refused hop review is shown', async () => {
  const asked: boolean[] = []
  const shown: Array<string | null> = []
  const refusal = new Error('the computer refused')
  await changeHopReview(
    {
      setHopReview: async (on) => {
        asked.push(on)
        throw refusal
      },
      setError: (message) => {
        shown.push(message)
      },
    },
    true,
  )
  assert.deepEqual(asked, [true])
  assert.deepEqual(shown, [errorText(refusal)])
})

test('a refusal carried as a message object is shown', async () => {
  const shown: Array<string | null> = []
  const refusal = { message: 'refused by the computer' }
  await changeHopReview(
    {
      setHopReview: async () => {
        throw refusal
      },
      setError: (message) => {
        shown.push(message)
      },
    },
    false,
  )
  assert.deepEqual(shown, [errorText(refusal)])
})

test('an accepted hop review shows no error', async () => {
  const asked: boolean[] = []
  let shown = 0
  await changeHopReview(
    {
      setHopReview: async (on) => {
        asked.push(on)
      },
      setError: () => {
        shown += 1
      },
    },
    false,
  )
  assert.deepEqual(asked, [false])
  assert.equal(shown, 0)
})

test('a refusal still settles so the card can leave busy', async () => {
  const busy: boolean[] = []
  const run = <T,>(work: () => Promise<T>): Promise<T> => {
    busy.push(true)
    return work().finally(() => busy.push(false))
  }
  await run(() =>
    changeHopReview(
      {
        setHopReview: async () => {
          throw new Error('refused')
        },
        setError: () => {},
      },
      true,
    ),
  )
  assert.deepEqual(busy, [true, false])
})
