#!/usr/bin/env node
// Checks what host/crates/memory/src/prompt_caches.json records against the web again: whether each source still says
// the words quoted from it, and whether the prices are still models.dev's. What it can't settle it lists for a person or
// an agent to read. The whole re-scan, and what each field means: docs/reference/prompt-caches.md
//
//   node tools/prompt-caches.mjs           report; exits 1 if a quote is gone, a page can't be read or a price changed
//   node tools/prompt-caches.mjs --write   also saves the new prices, and today as the day of every entry that holds
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const LINE_WIDTH = 140
const FILE = join(import.meta.dirname, '..', 'host/crates/memory/src/prompt_caches.json')
const PRICES = 'https://models.dev/api.json'
const TIMEOUT_MS = 40_000

const ENTITIES = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', rsquo: "'", lsquo: "'", rdquo: '"', ldquo: '"', ndash: '-', mdash: '-', hellip: '…',
}

/** The words and numbers alone, for comparing: no markup (HTML or Markdown), entities, spaces or punctuation, which the
 *  forms a page comes in write differently. A number's point and its percent sign stay: 1.25 isn't 125, nor 10% 10. */
export function words(text) {
  return text
    .replace(/<[^>]*>/g, '')
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/&#x([0-9a-f]+);/gi, (_, hex) => String.fromCodePoint(parseInt(hex, 16)))
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
    .replace(/&([a-z]+);/gi, (whole, name) => ENTITIES[name.toLowerCase()] ?? whole)
    .replace(/(?!%|(?<=\d)\.\d)[\s\p{P}\p{Cf}`|]/gu, '')
}

/** Where a page may be had as plain text, best first, and last the page itself. */
export function addresses(url) {
  const page = new URL(url)
  if (page.hostname === 'github.com') return [url.replace('https://github.com/', 'https://raw.githubusercontent.com/').replace('/blob/', '/'), url]
  if (/\.(txt|md)$/.test(page.pathname)) return [url]
  const path = page.pathname.replace(/\/$/, '').replace(/\.html$/, '')
  return ['.md', '.md.txt'].map((end) => `${page.origin}${path}${end}${page.search}`).concat(url)
}

/** A price as the file writes it, from models.dev's: what a token costs as a multiple of an uncached input token's. */
export function priceOf(models, { model, write, documentedWrite }) {
  const slash = model.indexOf('/')
  const cost = models[model.slice(0, slash)]?.models[model.slice(slash + 1)]?.cost
  if (!cost?.input || !cost.cache_read) return null
  const times = (price) => Number((price / cost.input).toPrecision(3))
  return {
    model,
    read: times(cost.cache_read),
    // No price of its own (or free storage): written at the input's price.
    write: documentedWrite ? write : Math.max(times(cost.cache_write ?? 0), 1),
    output: times(cost.output),
    ...(documentedWrite && { documentedWrite }),
  }
}

/** Whether words can settle an entry: what is documented, and what an agent asks for. That a page still says nothing,
 *  or a log what it said, only reading it does. */
const settled = ({ evidence = 'documented', sources }) => evidence === 'documented' && sources.some((s) => s.quote)

/** Every page an entry quotes: for its facts, and for the field that reports its time. */
const quotes = ({ sources, reports }) => [...sources, reports].filter((source) => source?.quote)

/** The pages read for a field that says how long a cache lasts, each with the entries it names none for: only reading
 *  them again shows one added since. */
export function silent(entries) {
  const pages = new Map()
  for (const { id, reports, sources } of entries) {
    if (reports) continue
    for (const { url, quote } of sources) if (!quote) pages.set(url, (pages.get(url) ?? new Set()).add(id))
  }
  return [...pages].map(([url, ids]) => `${url} (${[...ids].join(', ')})`)
}

/** What became of each entry, a cache or an agent. `pages`: every source's texts by its address (empty: it couldn't
 *  be read). */
export function review(entries, { pages, models }) {
  return entries.map((entry) => {
    const quoted = quotes(entry)
    const says = ({ url, quote }) => pages.get(url).some((text) => words(text).includes(words(quote)))
    const unread = quoted.filter((s) => pages.get(s.url).length === 0)
    const gone = quoted.filter((s) => !unread.includes(s) && !says(s))
    const price = entry.price && priceOf(models, entry.price)
    return {
      entry,
      unread,
      gone,
      price,
      unpriced: Boolean(entry.price) && !price,
      repriced: Boolean(price) && JSON.stringify(price) !== JSON.stringify(entry.price),
      holds: settled(entry) && unread.length === 0 && gone.length === 0,
    }
  })
}

/** The entries as they are now: new prices, and `today` as the day of those that hold. */
export function updated(results, today) {
  return results.map(({ entry, price, holds }) => ({ ...entry, ...(price && { price }), checked: holds ? today : entry.checked }))
}

/** `value` as JSON to read and compare by eye: what fits on a line is on one. */
export function layout(value, indent = '') {
  const line = JSON.stringify(value, null, 1).replace(/\n\s*/g, ' ')
  if (value === null || typeof value !== 'object' || indent.length + line.length <= LINE_WIDTH) return line
  const inner = `${indent}  `
  const parts = Array.isArray(value)
    ? value.map((item) => layout(item, inner))
    : Object.entries(value).map(([key, item]) => `${JSON.stringify(key)}: ${layout(item, inner)}`)
  const [open, close] = Array.isArray(value) ? '[]' : '{}'
  return `${open}\n${parts.map((part) => inner + part).join(',\n')}\n${indent}${close}`
}

/** What `results` say, and of `measured` whose use it was: no page says it, so only measuring again could tell. */
function report(results, measured) {
  const list = (title, lines) => (lines.length ? [`\n${title}`, ...lines.map((line) => `  ${line}`)] : [])
  const each = (key, line) => results.flatMap((r) => r[key].map((source) => line(r.entry.id, source)))
  const only = (test, line) => results.filter(test).map((r) => line(r.entry, r))
  const price = (p) => `${p.read} / ${p.write} / ${p.output}`
  return [
    `${results.filter((r) => r.holds).length} of ${results.length} entries still say what is recorded.`,
    ...list('No longer says it (find what the page says now):', each('gone', (id, s) => `${id}: ${s.url}\n    "${s.quote}"`)),
    ...list("Couldn't be read (open it in a browser):", each('unread', (id, s) => `${id}: ${s.url}`)),
    ...list('New prices (read / write / output):', only((r) => r.repriced, (c, r) => `${c.id}: ${price(c.price)} -> ${price(r.price)}`)),
    ...list('Not on models.dev any more (pick another model of the maker):', only((r) => r.unpriced, (c) => `${c.id}: ${c.price.model}`)),
    ...list('Read these for a time they may state by now:', only((r) => !settled(r.entry), (c) => `${c.id} (${c.checked}): ${[...new Set(c.sources.map((s) => s.url))].join(' ')}`)),
    ...list('Read these for a field that says by now how long a cache lasts:', silent(results.map((r) => r.entry))),
    ...list('Measured, not on any page (measure again once its agent or its prices change):', measured.map((m) => `${m.cache} (${m.from} to ${m.to})`)),
  ].join('\n')
}

async function read(url) {
  // A generic browser's name: some sites give a script nothing. Nothing here says who asks.
  const answer = await fetch(url, { headers: { 'user-agent': 'Mozilla/5.0' }, signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!answer.ok) throw new Error(`${answer.status} ${url}`)
  return answer.text()
}

async function main(write) {
  const file = JSON.parse(readFileSync(FILE, 'utf8'))
  const entries = [...file.caches, ...file.agents]
  const urls = [...new Set(entries.flatMap(quotes).map((s) => s.url))]
  const texts = async (url) => {
    const tried = await Promise.allSettled(addresses(url).map(read))
    return [url, tried.filter((t) => t.status === 'fulfilled').map((t) => t.value)]
  }
  const [models, ...pages] = await Promise.all([read(PRICES).then(JSON.parse), ...urls.map(texts)])
  const results = review(entries, { pages: new Map(pages), models })
  console.log(report(results, file.measured))
  if (write) {
    const now = updated(results, new Date().toISOString().slice(0, 10))
    const count = file.caches.length
    writeFileSync(FILE, `${layout({ ...file, caches: now.slice(0, count), agents: now.slice(count) })}\n`)
  }
  const open = (r) => r.gone.length || r.unread.length || r.unpriced || (r.repriced && !write)
  process.exitCode = results.some(open) ? 1 : 0
}

if (import.meta.main) await main(process.argv.includes('--write'))
