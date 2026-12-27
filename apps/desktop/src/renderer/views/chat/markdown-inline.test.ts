import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { parseInline, boldMarkerBesideCode, type Inline } from './markdown-inline.ts'

/** The cases every client's renderer checks (docs/reference/fixtures/bare-links.json). */
const bareLinkCases = () =>
  (JSON.parse(readFileSync(new URL('../../../../../../docs/reference/fixtures/bare-links.json', import.meta.url), 'utf8')) as {
    cases: { text: string; links: [string, string][] }[]
  }).cases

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

/** Every link among `pieces`, in order, as [label, url]. */
function links(pieces: Inline[]): [string, string][] {
  const text = (p: Inline): string => (typeof p === 'string' ? p : p.kind === 'code' ? p.text : p.children.map(text).join(''))
  return pieces.flatMap((p): [string, string][] => (typeof p === 'string' || p.kind === 'code' ? [] : p.kind === 'link' ? [[text(p), p.url]] : links(p.children)))
}

test('bare web addresses link as every client links them', () => {
  for (const { text, links: expected } of bareLinkCases()) assert.deepEqual(links(parseInline(text)), expected, text)
})

test('a bare address is marked bare, its sentence punctuation left as text', () => {
  assert.deepEqual(parseInline('see https://a.dev/x.'), ['see ', { kind: 'link', url: 'https://a.dev/x', children: ['https://a.dev/x'], bare: true }, '.'])
})

test('a `_` or `*` inside a bare address stays the address, not emphasis', () => {
  assert.deepEqual(links(parseInline('at https://a.dev/_x_/y and *b*')), [['https://a.dev/_x_/y', 'https://a.dev/_x_/y']])
})

test('an address touching a code span, or in an unparsed link address, stays text', () => {
  assert.deepEqual(links(parseInline('[x](https://a.dev/`b`)')), [])
  assert.deepEqual(links(parseInline('https://a.dev/`b`')), [])
})
