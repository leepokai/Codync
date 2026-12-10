import { test } from 'node:test'
import assert from 'node:assert/strict'
import { parseInline, boldMarkerBesideCode } from './markdown-inline.ts'

test('bold that opens or closes on a code span is bold, with the code inside', () => {
  assert.deepEqual(parseInline('**`.env` 裡的 key 逐一判斷**'), [
    { kind: 'strong', children: [{ kind: 'code', text: '.env' }, ' 裡的 key 逐一判斷'] },
  ])
  assert.deepEqual(parseInline('see **keys in `.env`** now'), [
    'see ',
    { kind: 'strong', children: ['keys in ', { kind: 'code', text: '.env' }] },
    ' now',
  ])
})

test('nothing inside a code span is styled', () => {
  assert.deepEqual(parseInline('run `a **b** c` then *go*'), [
    'run ',
    { kind: 'code', text: 'a **b** c' },
    ' then ',
    { kind: 'em', children: ['go'] },
  ])
})

test('links, strike and plain text read as before', () => {
  assert.deepEqual(parseInline('[the `docs`](https://x.dev) ~~old~~'), [
    { kind: 'link', url: 'https://x.dev', children: ['the ', { kind: 'code', text: 'docs' }] },
    ' ',
    { kind: 'strike', children: ['old'] },
  ])
  assert.deepEqual(parseInline('snake_case stays'), ['snake_case stays'])
  // Globs on either side of a code span are no emphasis.
  assert.deepEqual(parseInline('*.js and `x` and *.ts'), ['*.js and ', { kind: 'code', text: 'x' }, ' and *.ts'])
  assert.deepEqual(parseInline('a lone ` backtick'), ['a lone ` backtick'])
})

test('a `**` left beside a code span is noticed, other `**` are not', () => {
  assert.equal(boldMarkerBesideCode(parseInline('**`.env` 裡的 key 逐一判斷**')), false)
  assert.equal(boldMarkerBesideCode(parseInline('run `a ** b`')), false)
  assert.equal(boldMarkerBesideCode(parseInline('a ** b')), false)
  assert.equal(boldMarkerBesideCode(['**', { kind: 'code', text: '.env' }, ' keys**']), true)
})

test('a code span in a link address leaves it text', () => {
  assert.deepEqual(parseInline('[x](https://a.dev/`b`)'), ['[x](https://a.dev/', { kind: 'code', text: 'b' }, ')'])
})
