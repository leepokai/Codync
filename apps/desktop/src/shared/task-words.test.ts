import assert from 'node:assert/strict'
import test from 'node:test'
import { parseTaskWords, saidBy } from './task-words.ts'

test('a task keeps its brief and what was said since, with who and when', () => {
  const words = parseTaskWords({
    title: 'Docs', by: 'bot', name: null, at: 5, brief: 'Write them.',
    later: [{ by: 'user', name: null, at: null, text: 'short' }, { by: 'app', name: 'Linear', at: 9, text: 'ship it' }, { by: 'bot', at: 10 }, null],
  })
  assert.deepEqual(words.brief, { by: 'bot', name: null, at: 5, text: 'Write them.' })
  assert.equal(words.later.length, 2, 'nothing without words')
  assert.deepEqual([words.brief, ...words.later].map((one) => saidBy(one, 'Ada', (s) => s)), ['Ada', 'You', 'Linear'])
  assert.equal(words.later[0]?.at, null)
})

test('an answer this app cannot read shows nothing instead of failing', () => {
  assert.deepEqual(parseTaskWords(null), { brief: { by: 'bot', name: null, at: null, text: '' }, later: [] })
  assert.equal(parseTaskWords({ by: 'someone', brief: 'x' }).brief.by, 'bot')
})
