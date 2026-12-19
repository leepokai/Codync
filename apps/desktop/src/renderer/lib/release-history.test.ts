import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  fetchReleaseHistory,
  latestAvailable,
  parseLatestRelease,
  parseReleaseHistory,
  readReleaseHistoryCache,
  writeReleaseHistoryCache,
  RELEASE_HISTORY_CACHE,
  RELEASES_LATEST_URL,
  RELEASES_URL,
  ReleaseHistoryError,
  type ReleaseEntry,
  type ReleaseHistory,
} from './release-history.ts'

const release = (tag: string, extra: Record<string, unknown> = {}) => ({
  tag_name: tag,
  draft: false,
  prerelease: false,
  published_at: '2026-03-01T12:00:00Z',
  body: 'Notes',
  ...extra,
})

/** A fetch that answers the list and the latest release, recording what it was asked. */
function github(list: unknown, latest: unknown, asked: string[] = []) {
  return async (url: string | URL | Request) => {
    asked.push(String(url))
    return String(url) === RELEASES_LATEST_URL
      ? new Response(JSON.stringify(latest), { status: 200 })
      : new Response(JSON.stringify(list), { status: 200 })
  }
}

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

test('the latest release names its version, or none when it is not one the app ships', () => {
  assert.equal(parseLatestRelease(release('v2.64.0')), '2.64.0')
  assert.equal(parseLatestRelease(release('v2.64.0', { draft: true })), null)
  assert.equal(parseLatestRelease(release('v2.64.0', { prerelease: true })), null)
  assert.equal(parseLatestRelease(release('nightly-2026-01-01')), null)
  assert.equal(parseLatestRelease(null), null)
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
  assert.throws(() => parseReleaseHistory({ message: 'rate limited' }), { kind: 'invalid' })
  assert.throws(() => parseReleaseHistory(null), { kind: 'invalid' })
})

test('the cache comes back whole or not at all', () => {
  const entries: ReleaseEntry[] = [{ version: '2.64.0', date: '2026-03-01T12:00:00Z', notes: 'Notes' }]
  const history: ReleaseHistory = { releases: entries, latest: '2.64.0' }
  const kept = new Map<string, string>()
  writeReleaseHistoryCache(history, { setItem: (key, value) => void kept.set(key, value) }, 1_000)
  assert.deepEqual(readReleaseHistoryCache({ getItem: (key) => kept.get(key) ?? null }), { ...history, fetchedAt: 1_000 })
  assert.ok(kept.has(RELEASE_HISTORY_CACHE))

  // A tampered release, a latest that is not a version, or half a list leaves the cache out rather than drawing
  // unreadable parts.
  const tampered = new Map(kept)
  tampered.set(RELEASE_HISTORY_CACHE, JSON.stringify({ releases: [{ version: 'two', notes: 'N', date: null }], latest: null, fetchedAt: 1 }))
  assert.equal(readReleaseHistoryCache({ getItem: (key) => tampered.get(key) ?? null }), null)
  const badLatest = new Map(kept)
  badLatest.set(RELEASE_HISTORY_CACHE, JSON.stringify({ ...history, latest: 'latest', fetchedAt: 1 }))
  assert.equal(readReleaseHistoryCache({ getItem: (key) => badLatest.get(key) ?? null }), null)
  const mixed = new Map(kept)
  mixed.set(RELEASE_HISTORY_CACHE, JSON.stringify({ ...history, releases: [...entries, { version: '2.63.0' }], fetchedAt: 1 }))
  assert.equal(readReleaseHistoryCache({ getItem: (key) => mixed.get(key) ?? null }), null)
  assert.equal(readReleaseHistoryCache({ getItem: () => '{' }), null)
})

test('the available release is the updater\'s answer, or GitHub\'s latest above the one installed', () => {
  assert.equal(latestAvailable('2.63.0', '2.65.0', '2.64.0'), '2.64.0')
  assert.equal(latestAvailable('2.63.0', '2.65.0', null), '2.65.0')
  assert.equal(latestAvailable('2.65.0', '2.65.0', null), null)
  assert.equal(latestAvailable('2.66.0', '2.65.0', null), null)
  // An updater answer below the installed version, or one that doesn't read as a version, marks nothing.
  assert.equal(latestAvailable('2.65.0', '2.66.0', '2.64.0'), null)
  assert.equal(latestAvailable('2.63.0', '2.65.0', 'garbage'), null)
})

test('the fetch asks for the releases and the latest one, and refuses a failed answer', async () => {
  const asked: string[] = []
  const history = await fetchReleaseHistory(github([release('v2.63.0')], release('v2.63.0'), asked))
  assert.deepEqual(asked.sort(), [RELEASES_LATEST_URL, RELEASES_URL].sort())
  assert.deepEqual(history.releases.map((entry) => entry.version), ['2.63.0'])
  assert.equal(history.latest, '2.63.0')

  // No releases yet: GitHub answers 404 for the latest one, which is an empty history, not a failure.
  const empty = await fetchReleaseHistory(async (url) => String(url) === RELEASES_LATEST_URL
    ? new Response('{}', { status: 404 })
    : new Response('[]', { status: 200 }))
  assert.deepEqual(empty, { releases: [], latest: null })

  await assert.rejects(
    fetchReleaseHistory(async () => new Response('{}', { status: 403 })),
    (error: unknown) => error instanceof ReleaseHistoryError && error.kind === 'http',
  )
  await assert.rejects(
    fetchReleaseHistory(async () => { throw new TypeError('offline') }),
    (error: unknown) => error instanceof ReleaseHistoryError && error.kind === 'network',
  )
  await assert.rejects(
    fetchReleaseHistory(github({ message: 'rate limited' }, release('v2.63.0'))),
    (error: unknown) => error instanceof ReleaseHistoryError && error.kind === 'invalid',
  )
})
