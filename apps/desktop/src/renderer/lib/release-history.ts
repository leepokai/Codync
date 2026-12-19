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

/** The releases and the one GitHub marks latest, which is what the updater may offer. */
export interface ReleaseHistory {
  releases: ReleaseEntry[]
  /**
   * GitHub's latest release, `major.minor.patch` or null. The release gate moves that mark only to a version both
   * phone apps support, so a release still waiting on a store is published but not latest, and the updater won't
   * offer it yet.
   */
  latest: string | null
}

export interface ReleaseHistoryCache extends ReleaseHistory {
  fetchedAt: number
}

/** Why the history couldn't be read: GitHub wasn't reachable, refused the request, or answered something else. */
export type ReleaseHistoryFailure = 'network' | 'http' | 'invalid'

export class ReleaseHistoryError extends Error {
  readonly kind: ReleaseHistoryFailure
  constructor(kind: ReleaseHistoryFailure, message: string) {
    super(message)
    this.kind = kind
    this.name = 'ReleaseHistoryError'
  }
}

/** The public releases of the desktop app (the same repository electron-updater checks). */
export const RELEASES_URL = 'https://api.github.com/repos/leepokai/Codync/releases?per_page=100'
/** The release GitHub marks latest: the one the release gate approved for the phone apps, and the updater's target. */
export const RELEASES_LATEST_URL = 'https://api.github.com/repos/leepokai/Codync/releases/latest'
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
  if (!Array.isArray(value)) throw new ReleaseHistoryError('invalid', 'GitHub returned no release list.')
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

/** The version of GitHub's latest release, if the answer is one the desktop app ships. */
export function parseLatestRelease(value: unknown): string | null {
  if (typeof value !== 'object' || value === null) return null
  const release = value as Record<string, unknown>
  if (release.draft === true || release.prerelease === true) return null
  const match = typeof release.tag_name === 'string' ? VERSION_TAG.exec(release.tag_name.trim()) : null
  return match ? match[1]! : null
}

/** The releases GitHub published, and its latest, or an error when a request or its answer failed. */
export async function fetchReleaseHistory(fetchImpl: typeof fetch = fetch): Promise<ReleaseHistory> {
  // Both answer from the same API, so they are asked together; the latest one may be 404 on a repository with no
  // releases yet, which is an empty history rather than a failure.
  const [list, latest] = await Promise.all([
    request(fetchImpl, RELEASES_URL, false),
    request(fetchImpl, RELEASES_LATEST_URL, true),
  ])
  return { releases: parseReleaseHistory(list), latest: parseLatestRelease(latest) }
}

/**
 * The release the panel calls available: the updater's when it has one, else GitHub's latest when that is above the
 * installed version. A published release that is not latest (a store review still holds it) is never called available.
 */
export function latestAvailable(installedVersion: string, latestVersion: string | null, availableVersion: string | null): string | null {
  const offered = availableVersion ?? latestVersion
  if (!offered) return null
  const version = parseVersion(offered)?.join('.') ?? null
  return version && isBelow(installedVersion, version) ? version : null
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
    const { releases, latest, fetchedAt } = parsed as Record<string, unknown>
    if (!Array.isArray(releases) || typeof fetchedAt !== 'number' || !Number.isFinite(fetchedAt)) return null
    if (latest !== null && (typeof latest !== 'string' || !/^\d+\.\d+\.\d+$/.test(latest))) return null
    const entries = releases.map(releaseEntry)
    if (entries.some((entry) => entry === null)) return null
    return { releases: (entries as ReleaseEntry[]).slice(0, MAX_RELEASES), latest, fetchedAt }
  } catch {
    return null
  }
}

export function writeReleaseHistoryCache(history: ReleaseHistory, storage: Pick<Storage, 'setItem'> = localStorage, now = Date.now()) {
  try {
    storage.setItem(RELEASE_HISTORY_CACHE, JSON.stringify({ ...history, fetchedAt: now } satisfies ReleaseHistoryCache))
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

/** One answer's JSON; `missing` when a 404 is allowed (the latest release of a repository with no releases). */
async function request(fetchImpl: typeof fetch, url: string, allowNotFound: boolean): Promise<unknown> {
  let response: Response
  try {
    response = await fetchImpl(url, {
      headers: { Accept: 'application/vnd.github+json' },
      signal: AbortSignal.timeout(15_000),
    })
  } catch (error: unknown) {
    throw new ReleaseHistoryError('network', `Could not reach GitHub: ${error instanceof Error ? error.message : String(error)}`)
  }
  if (!response.ok) {
    if (allowNotFound && response.status === 404) return null
    throw new ReleaseHistoryError('http', `GitHub answered ${response.status}.`)
  }
  try {
    return await response.json()
  } catch {
    throw new ReleaseHistoryError('invalid', 'GitHub answered with no JSON.')
  }
}
