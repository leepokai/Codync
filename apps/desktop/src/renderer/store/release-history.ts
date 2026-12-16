import {
  fetchReleaseHistory,
  readReleaseHistoryCache,
  writeReleaseHistoryCache,
  ReleaseHistoryError,
  RELEASE_HISTORY_MAX_AGE,
  type ReleaseEntry,
} from '../lib/release-history.ts'
import { Observable } from '../lib/observable'
import { analytics } from './analytics'

/**
 * Settings > Updates' release history: what GitHub has published for the desktop app. The cache shows at once and
 * the list loads when the page opens unless what it shows is still fresh, so a window left open all day picks up a
 * new release when the page is opened again, and repeated visits don't spend the unauthenticated GitHub API's hourly
 * allowance.
 */
export class ReleaseHistoryStore extends Observable {
  /** The list, null until one is known (from the cache or GitHub). */
  releases: ReleaseEntry[] | null = null
  /** GitHub's latest release, which the updater may offer; null until known or when there is none. */
  latest: string | null = null
  /** A request is running; the list on screen (if any) stays. */
  loading = false
  /** The last request failed. A cache that is still on screen then shows with a retry, never as if it were current. */
  failed = false
  /** When the list on screen was fetched (or cached), for deciding whether opening the page loads again. */
  private fetchedAt: number | null = null
  private pending: Promise<void> | null = null

  /** Called when the page opens: show what was kept, then load unless what is shown is still fresh. */
  open() {
    if (this.releases === null) {
      const cached = readReleaseHistoryCache()
      if (cached) {
        this.releases = cached.releases
        this.latest = cached.latest
        this.fetchedAt = cached.fetchedAt
        this.changed()
      }
    }
    if (this.pending) return
    if (this.releases !== null && this.fetchedAt !== null && Date.now() - this.fetchedAt < RELEASE_HISTORY_MAX_AGE) return
    void this.refresh()
  }

  /** Loads the list again, from Retry or a stale one. One request at a time. */
  refresh(): Promise<void> {
    if (this.pending) return this.pending
    this.loading = true
    this.failed = false
    this.changed()
    this.pending = fetchReleaseHistory()
      .then(({ releases, latest }) => {
        this.releases = releases
        this.latest = latest
        this.fetchedAt = Date.now()
        writeReleaseHistoryCache({ releases, latest }, localStorage, this.fetchedAt)
        analytics.track({ event: 'release_history_loaded', outcome: 'loaded' })
      })
      .catch((error: unknown) => {
        this.failed = true
        analytics.track({
          event: 'release_history_loaded',
          outcome: 'failed',
          error: error instanceof ReleaseHistoryError ? error.kind : 'invalid',
        })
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
