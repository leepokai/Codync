import assert from 'node:assert/strict'
import { test } from 'node:test'
import { addresses, layout, priceOf, review, silent, updated, words } from './prompt-caches.mjs'

const documented = {
  id: 'maker-5m', evidence: 'documented', checked: '2026-12-01',
  sources: [{ url: 'https://maker.example/docs/caching', quote: 'The `default` time is 5 minutes, "reset" on each hit.' }],
  price: { model: 'maker/large', read: 0.1, write: 1.25, output: 5 },
}
const models = { maker: { models: { large: { cost: { input: 4, cache_read: 0.4, cache_write: 5, output: 20 } } } } }
const page = (text) => new Map([['https://maker.example/docs/caching', text === null ? [] : [text]]])
const one = (cache, pages, prices = models) => review([cache], { pages, models: prices })[0]

test('words match across markup, entities, quote marks and line breaks', () => {
  const html = '<p>The <code>default</code> time is <b>5</b>&nbsp;minutes,\n &ldquo;reset&#x201d; on <a href="/x">each</a> hit.</p>'
  const markdown = 'The `default` time is **5** minutes, “reset” on [each](https://maker.example/x)\nhit.'
  for (const text of [html, markdown]) assert.ok(words(text).includes(words(documented.sources[0].quote)), text)
  assert.ok(!words('The default time is 10 minutes').includes(words('default time is 5 minutes')))
})

test('punctuation makes no difference, a number and its unit do', () => {
  const quote = words('Cache writes: 1,024 tokens or more, billed at 1.25 times (10% off).')
  const says = (text) => words(text).includes(quote)
  for (const text of [
    '| Cache writes | 1024 tokens or more | billed at 1.25 times | 10% off |',
    '<td>Cache writes</td><td>1,024 tokens \u2013 or more &mdash; billed at 1.25\u200b times</td><td>\u201c10% off\u201d</td>',
  ]) assert.ok(says(text), text)
  for (const text of [
    'Cache writes: 1,024 tokens or more, billed at 12.5 times (10% off).',
    'Cache writes: 1,024 tokens or more, billed at 1.25 times (10 off).',
    'Cache writes: 10.24 tokens or more, billed at 1.25 times (10% off).',
  ]) assert.ok(!says(text), text)
})

test('a page is looked for as text first, and at its own address last', () => {
  assert.deepEqual(addresses('https://maker.example/docs/caching.html'), [
    'https://maker.example/docs/caching.md', 'https://maker.example/docs/caching.md.txt', 'https://maker.example/docs/caching.html',
  ])
  assert.deepEqual(addresses('https://maker.example/llms.txt'), ['https://maker.example/llms.txt'])
  assert.equal(addresses('https://github.com/o/r/blob/main/src/a.ts')[0], 'https://raw.githubusercontent.com/o/r/main/src/a.ts')
})

test('a price is a multiple of the input price, a write without one the input price itself', () => {
  assert.deepEqual(priceOf(models, documented.price), documented.price)
  const free = { maker: { models: { large: { cost: { input: 3, cache_read: 0.1, cache_write: 0, output: 10 } } } } }
  assert.deepEqual(priceOf(free, documented.price), { model: 'maker/large', read: 0.0333, write: 1, output: 3.33 })
  const byHand = { ...documented.price, write: 2, documentedWrite: true }
  assert.deepEqual(priceOf(models, byHand), byHand, 'models.dev lists the default time only')
  assert.equal(priceOf({}, documented.price), null)
})

test('an entry whose words are still there holds, and is dated today', () => {
  const result = one(documented, page('The default time is 5 minutes, "reset" on each hit. More.'))
  assert.ok(result.holds && !result.repriced && !result.unpriced)
  assert.equal(updated([result], '2026-12-31')[0].checked, '2026-12-31')
})

test('an entry whose words are gone, or whose page is, keeps its day until someone read it', () => {
  const gone = one(documented, page('The default time is 10 minutes.'))
  assert.equal(gone.gone.length, 1)
  const unread = one(documented, page(null))
  assert.deepEqual([unread.unread.length, unread.gone.length], [1, 0])
  assert.deepEqual(updated([gone, unread], '2026-12-31').map((c) => c.checked), ['2026-12-01', '2026-12-01'])
})

test('a new price is saved, one no longer listed is left as it was', () => {
  const dearer = { maker: { models: { large: { cost: { input: 4, cache_read: 0.2, cache_write: 5, output: 20 } } } } }
  const text = page('The default time is 5 minutes, "reset" on each hit.')
  const result = one(documented, text, dearer)
  assert.ok(result.repriced)
  assert.equal(updated([result], '2026-12-31')[0].price.read, 0.05)
  const unlisted = one(documented, text, {})
  assert.ok(unlisted.unpriced && !unlisted.repriced)
  assert.deepEqual(updated([unlisted], '2026-12-31')[0].price, documented.price)
})

test('an entry nobody documents never holds by itself: a page may state a time by now', () => {
  const unstated = { ...documented, evidence: 'unstated', price: null }
  const result = one(unstated, page('The default time is 5 minutes, "reset" on each hit.'))
  assert.equal(result.holds, false)
  assert.equal(result.unpriced, false)
})

test('what an agent asks for holds while its source says it, and needs reading where it says nothing', () => {
  const agent = { id: 'agent', asks: 'No time.', sources: documented.sources, checked: '2026-12-01' }
  const held = one(agent, page('The default time is 5 minutes, "reset" on each hit.'))
  assert.deepEqual(updated([held], '2026-12-31')[0], { ...agent, checked: '2026-12-31' })
  assert.equal(one({ ...agent, sources: [{ url: 'https://maker.example/docs' }] }, page(null)).holds, false)
})

test('the words that name a reported time are checked as any other', () => {
  const says = 'The default time is 5 minutes, "reset" on each hit.'
  const reporting = (quote) => ({ ...documented, reports: { field: 'usage.kept', url: documented.sources[0].url, quote } })
  assert.ok(one(reporting('The default time is 5 minutes'), page(says)).holds)
  const renamed = one(reporting('usage.kept is in seconds'), page(says))
  assert.deepEqual([renamed.holds, renamed.gone.map((s) => s.quote)], [false, ['usage.kept is in seconds']])
})

test('a page that named no such field is listed once, with whom it is about', () => {
  const api = { url: 'https://maker.example/api' }
  const quiet = (id, sources) => ({ id, reports: null, sources: [...documented.sources, ...sources] })
  const reports = { field: 'usage.kept', url: api.url, quote: 'kept' }
  const listed = silent([quiet('maker-5m', [api]), quiet('maker-1h', [api, { url: 'https://maker.example/acp' }]), { ...quiet('other', [api]), reports }])
  assert.deepEqual(listed, ['https://maker.example/api (maker-5m, maker-1h)', 'https://maker.example/acp (maker-1h)'])
})

test('the file keeps what fits on a line on one, and reads back the same', () => {
  const file = { routes: [{ agents: ['a', 'b'], models: ['x/*'], cache: 'c' }, { agents: ['a'], cache: 'd'.repeat(120) }], none: null }
  const text = layout(file)
  assert.deepEqual(JSON.parse(text), file)
  assert.ok(text.includes('\n    { "agents": [ "a", "b" ], "models": [ "x/*" ], "cache": "c" },\n'), text)
})
