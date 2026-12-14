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

test('a code span in a link address leaves it text, and the bare address in it still opens', () => {
  assert.deepEqual(parseInline('[x](https://a.dev/`b`)'), [
    '[x](',
    { kind: 'link', url: 'https://a.dev/', children: ['https://a.dev/'] },
    { kind: 'code', text: 'b' },
    ')',
  ])
})

test('bare web addresses are links, without the punctuation that ended them', () => {
  assert.deepEqual(parseInline('preview at http://localhost:18186 now'), [
    'preview at ',
    { kind: 'link', url: 'http://localhost:18186', children: ['http://localhost:18186'] },
    ' now',
  ])
  assert.deepEqual(parseInline('see https://example.com/x?y=1.'), [
    'see ',
    { kind: 'link', url: 'https://example.com/x?y=1', children: ['https://example.com/x?y=1'] },
    '.',
  ])
  // A closing bracket is the address's only when it opened one.
  assert.deepEqual(parseInline('(http://x.dev/a(b))'), [
    '(',
    { kind: 'link', url: 'http://x.dev/a(b)', children: ['http://x.dev/a(b)'] },
    ')',
  ])
})

test('something that only looks like a bare address stays text', () => {
  assert.deepEqual(parseInline('https:// alone'), ['https:// alone'])
  assert.deepEqual(parseInline('`http://x.dev` in code'), [{ kind: 'code', text: 'http://x.dev' }, ' in code'])
  assert.deepEqual(parseInline('ftp://x.dev stays'), ['ftp://x.dev stays'])
})

test('a bare address in a link label keeps the label’s own link', () => {
  assert.deepEqual(parseInline('[see http://a.dev](https://b.dev)'), [
    { kind: 'link', url: 'https://b.dev', children: ['see http://a.dev'] },
  ])
})

test('a bare address keeps the emphasis around it', () => {
  assert.deepEqual(parseInline('**https://x.dev**'), [
    { kind: 'strong', children: [{ kind: 'link', url: 'https://x.dev', children: ['https://x.dev'] }] },
  ])
  assert.deepEqual(parseInline('*https://x.dev*'), [
    { kind: 'em', children: [{ kind: 'link', url: 'https://x.dev', children: ['https://x.dev'] }] },
  ])
})
