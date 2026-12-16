import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  fetchReleaseHistory,
  latestAvailable,
  parseReleaseHistory,
  readReleaseHistoryCache,
  writeReleaseHistoryCache,
  RELEASE_HISTORY_CACHE,
  type ReleaseEntry,
} from './release-history.ts'

const release = (tag: string, extra: Record<string, unknown> = {}) => ({
  tag_name: tag,
  draft: false,
  prerelease: false,
  published_at: '2026-03-01T12:00:00Z',
  body: 'Notes',
  ...extra,
})

test('the release history keeps finished desktop releases, newest first', () => {
  const entries = parseReleaseHistory([
    release('v2.10.2', { body: 'A patch' }),
    release('v2.10.0', { published_at: '2026-02-01T12:00:00Z' }),
    release('v2.9.4'),
  ])
  assert.deepEqual(entries.map((entry) => entry.version), ['2.10.2', '2.10.0', '2.9.4'])
  assert.equal(entries[0]!.notes, 'A patch')
  assert.equal(entries[1]!.date, '2026-02-01T12:00:00Z')
})

test('drafts, other tags and other kinds of entry are left out', () => {
  const entries = parseReleaseHistory([
    release('v2.64.0', { draft: true }),
    release('v2.62.0', { prerelease: true }),
    release('nightly-2026-01-01'),
    release('v2.64.0-rc.1'),
    { draft: false, body: 'no tag' },
    null,
    'not a release',
    release('v2.63.0'),
  ])
  assert.deepEqual(entries.map((entry) => entry.version), ['2.63.0'])
})

test('a release without usable notes or a date still lists its version', () => {
  const [entry] = parseReleaseHistory([release('v2.60.0', { body: null, published_at: 'not a date' })])
  assert.deepEqual(entry, { version: '2.60.0', date: null, notes: '' })
})

test('a release body longer than the window needs is cut', () => {
  const [entry] = parseReleaseHistory([release('v2.60.0', { body: 'x'.repeat(150_000) })])
  assert.equal(entry!.notes.length, 100_000)
})

test('an answer that is not a release list is an error, not an empty history', () => {
  assert.throws(() => parseReleaseHistory({ message: 'rate limited' }))
  assert.throws(() => parseReleaseHistory(null))
})

test('the cache comes back whole or not at all', () => {
  const entries: ReleaseEntry[] = [{ version: '2.64.0', date: '2026-03-01T12:00:00Z', notes: 'Notes' }]
  const kept = new Map<string, string>()
  writeReleaseHistoryCache(entries, { setItem: (key, value) => void kept.set(key, value) }, 1_000)
  assert.deepEqual(readReleaseHistoryCache({ getItem: (key) => kept.get(key) ?? null }), { releases: entries, fetchedAt: 1_000 })
  assert.ok(kept.has(RELEASE_HISTORY_CACHE))

  // A tampered release or half a list leaves the cache out rather than drawing unreadable parts.
  const tampered = new Map(kept)
  tampered.set(RELEASE_HISTORY_CACHE, JSON.stringify({ releases: [{ version: 'two', notes: 'N', date: null }], fetchedAt: 1 }))
  assert.equal(readReleaseHistoryCache({ getItem: (key) => tampered.get(key) ?? null }), null)
  const mixed = new Map(kept)
  mixed.set(RELEASE_HISTORY_CACHE, JSON.stringify({ releases: [...entries, { version: '2.63.0' }], fetchedAt: 1 }))
  assert.equal(readReleaseHistoryCache({ getItem: (key) => mixed.get(key) ?? null }), null)
  assert.equal(readReleaseHistoryCache({ getItem: () => '{' }), null)
})

test('the available release is the updater\'s answer, or the newest above the one installed', () => {
  assert.equal(latestAvailable('2.63.0', '2.65.0', '2.64.0'), '2.64.0')
  assert.equal(latestAvailable('2.63.0', '2.65.0', null), '2.65.0')
  assert.equal(latestAvailable('2.65.0', '2.65.0', null), null)
  assert.equal(latestAvailable('2.66.0', '2.65.0', null), null)
})

test('the fetch asks GitHub for the releases and refuses a failed answer', async () => {
  let asked = ''
  const entries = await fetchReleaseHistory(async (url) => {
    asked = String(url)
    return new Response(JSON.stringify([release('v2.63.0')]), { status: 200 })
  })
  assert.match(asked, /^https:\/\/api\.github\.com\/repos\/leepokai\/Codync\/releases\?per_page=100$/)
  assert.deepEqual(entries.map((entry) => entry.version), ['2.63.0'])

  await assert.rejects(fetchReleaseHistory(async () => new Response('{}', { status: 403 })), /403/)
})
