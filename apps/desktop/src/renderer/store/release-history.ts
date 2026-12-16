import {
  fetchReleaseHistory,
  readReleaseHistoryCache,
  writeReleaseHistoryCache,
  RELEASE_HISTORY_MAX_AGE,
  type ReleaseEntry,
} from '../lib/release-history.ts'
import { Observable } from '../lib/observable'

/**
 * Settings > Updates' release history: what GitHub has published for the desktop app. The cache shows at once and
 * the list loads once per window (or again when it is stale), so opening Settings repeatedly doesn't spend the
 * unauthenticated GitHub API's hourly allowance.
 */
export class ReleaseHistoryStore extends Observable {
  /** The list, null until one is known (from the cache or GitHub). */
  releases: ReleaseEntry[] | null = null
  /** A request is running; the list on screen (if any) stays. */
  loading = false
  /** The last request failed. A cache that is still on screen then shows with a retry, never as if it were current. */
  failed = false
  private opened = false
  private pending: Promise<void> | null = null

  /** Called when the page opens: show what was kept, then load unless the cache is still fresh. */
  open() {
    if (this.opened) return
    this.opened = true
    const cached = readReleaseHistoryCache()
    if (cached) {
      this.releases = cached.releases
      this.changed()
      if (Date.now() - cached.fetchedAt < RELEASE_HISTORY_MAX_AGE) return
    }
    void this.refresh()
  }

  /** Loads the list again, from Retry or an old cache. One request at a time. */
  refresh(): Promise<void> {
    if (this.pending) return this.pending
    this.loading = true
    this.failed = false
    this.changed()
    this.pending = fetchReleaseHistory()
      .then((releases) => {
        this.releases = releases
        writeReleaseHistoryCache(releases)
      })
      .catch((error: unknown) => {
        this.failed = true
        console.warn('release history: could not load the list', error)
      })
      .finally(() => {
        this.loading = false
        this.pending = null
        this.changed()
      })
    return this.pending
  }
}

export const releaseHistory = new ReleaseHistoryStore()
