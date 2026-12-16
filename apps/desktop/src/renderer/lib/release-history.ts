// The desktop app's release history, read from the public GitHub releases Codync already publishes
// (docs/features/release-history.md). The notes are untrusted text from the internet: they are kept
// as Markdown here and drawn by the chat's own renderer, which never runs HTML.

import { compareVersions, isBelow, parseVersion } from '../../shared/compat.ts'

/** One public desktop release: its version, when GitHub published it, and its Markdown notes. */
export interface ReleaseEntry {
  /** `major.minor.patch`, without the tag's leading `v`. */
  version: string
  /** The ISO 8601 time GitHub published it at; null when the release didn't say. */
  date: string | null
  /** The release body, as published. Empty when the release has no notes. */
  notes: string
}

export interface ReleaseHistoryCache {
  releases: ReleaseEntry[]
  fetchedAt: number
}

/** The public releases of the desktop app (the same repository electron-updater checks). */
export const RELEASES_URL = 'https://api.github.com/repos/leepokai/Codync/releases?per_page=100'
export const RELEASES_PAGE = 'https://github.com/leepokai/Codync/releases'
export const RELEASE_HISTORY_CACHE = 'releaseHistoryCache'
/** Notes change when a release does, not within the hour; this also keeps the unauthenticated API (60 requests an
 * hour for an address) well within its limit. */
export const RELEASE_HISTORY_MAX_AGE = 6 * 60 * 60_000

/** A release body larger than this is cut: a page in Settings never needs more. */
const MAX_NOTES = 100_000
/** GitHub returns at most a page of releases; older ones stay on the releases page. */
const MAX_RELEASES = 100
/** A desktop release's tag (`v2.64.0`); pre-release and other tags are not what the app ships. */
const VERSION_TAG = /^v(\d+\.\d+\.\d+)$/

/**
 * The release entries in GitHub's response: finished releases of a `v<major>.<minor>.<patch>` tag, newest first.
 * Anything else (drafts, pre-releases, another project's entries) is left out, and a response that is not a list is
 * an error, not an empty history.
 */
export function parseReleaseHistory(value: unknown): ReleaseEntry[] {
  if (!Array.isArray(value)) throw new Error('GitHub returned no release list.')
  const releases: ReleaseEntry[] = []
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue
    const release = item as Record<string, unknown>
    if (release.draft === true || release.prerelease === true) continue
    const match = typeof release.tag_name === 'string' ? VERSION_TAG.exec(release.tag_name.trim()) : null
    if (!match) continue
    const date = typeof release.published_at === 'string' && !Number.isNaN(Date.parse(release.published_at)) ? release.published_at : null
    const notes = typeof release.body === 'string' ? release.body.slice(0, MAX_NOTES) : ''
    releases.push({ version: match[1]!, date, notes })
  }
  return releases.sort((a, b) => compareVersions(b.version, a.version)).slice(0, MAX_RELEASES)
}

/** The releases GitHub published, or an error when the request or its answer failed. */
export async function fetchReleaseHistory(fetchImpl: typeof fetch = fetch): Promise<ReleaseEntry[]> {
  const response = await fetchImpl(RELEASES_URL, {
    headers: { Accept: 'application/vnd.github+json' },
    signal: AbortSignal.timeout(15_000),
  })
  if (!response.ok) throw new Error(`GitHub answered ${response.status}.`)
  return parseReleaseHistory(await response.json())
}

/** The release the panel calls available: the updater's when it has one, else the newest above the installed version. */
export function latestAvailable(installedVersion: string, newest: string | null, availableVersion: string | null): string | null {
  if (availableVersion) return parseVersion(availableVersion)?.join('.') ?? availableVersion
  return newest && isBelow(installedVersion, newest) ? newest : null
}

/**
 * What this window kept from the last answer. A cache is untrusted storage too: every entry is checked, and anything
 * unreadable leaves the whole cache out rather than half a history.
 */
export function readReleaseHistoryCache(storage: Pick<Storage, 'getItem'> = localStorage): ReleaseHistoryCache | null {
  try {
    const raw = storage.getItem(RELEASE_HISTORY_CACHE)
    if (!raw) return null
    const parsed: unknown = JSON.parse(raw)
    if (typeof parsed !== 'object' || parsed === null) return null
    const { releases, fetchedAt } = parsed as Record<string, unknown>
    if (!Array.isArray(releases) || typeof fetchedAt !== 'number' || !Number.isFinite(fetchedAt)) return null
    const entries = releases.map(releaseEntry)
    if (entries.some((entry) => entry === null)) return null
    return { releases: (entries as ReleaseEntry[]).slice(0, MAX_RELEASES), fetchedAt }
  } catch {
    return null
  }
}

export function writeReleaseHistoryCache(releases: ReleaseEntry[], storage: Pick<Storage, 'setItem'> = localStorage, now = Date.now()) {
  try {
    storage.setItem(RELEASE_HISTORY_CACHE, JSON.stringify({ releases, fetchedAt: now } satisfies ReleaseHistoryCache))
  } catch (error) {
    console.warn('release history: could not keep the list', error)
  }
}

function releaseEntry(value: unknown): ReleaseEntry | null {
  if (typeof value !== 'object' || value === null) return null
  const { version, date, notes } = value as Record<string, unknown>
  if (typeof version !== 'string' || !/^\d+\.\d+\.\d+$/.test(version)) return null
  if (typeof notes !== 'string' || (date !== null && typeof date !== 'string')) return null
  return { version, date: date === null ? null : date, notes: notes.slice(0, MAX_NOTES) }
}
