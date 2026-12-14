import type { AnalyticsEvent } from './analytics'

/** Sends one event; rejects when the host can't be reached, so the event waits for the next try. */
export type AnalyticsSender<T = AnalyticsEvent> = (event: T, signal: AbortSignal) => Promise<void>

/**
 * App-level events held until this computer's host answers, then sent one at a time in the order
 * they happened. Past `limit` waiting, the oldest go.
 */
export class AnalyticsQueue<T extends object = AnalyticsEvent> {
  private pending: T[] = []
  private sender: AnalyticsSender<T> | null = null
  private sending = false
  private inFlight: AbortController | null = null
  private connection = 0
  private readonly limit: number

  constructor(limit = 100) {
    this.limit = limit
  }

  track(event: T) {
    this.pending.push(event)
    if (this.pending.length > this.limit) this.pending.shift()
    void this.flush()
  }

  /** The host answered (how to reach it), or is gone (null). */
  connect(sender: AnalyticsSender<T> | null) {
    this.sender = sender
    this.connection++
    void this.flush()
  }

  clear() {
    this.pending = []
    this.inFlight?.abort()
  }

  private async flush() {
    if (this.sending) return
    this.sending = true
    try {
      for (let next = this.pending[0]; next && this.sender; next = this.pending[0]) {
        const connection = this.connection
        const attempt = new AbortController()
        this.inFlight = attempt
        try {
          await this.sender(next, attempt.signal)
        } catch {
          // Retry only on recovery, unless this attempt no longer owns the head.
          if (!attempt.signal.aborted && this.pending[0] === next && this.connection === connection) break
          continue
        } finally {
          this.inFlight = null
        }
        if (!attempt.signal.aborted && this.pending[0] === next) this.pending.shift()
      }
    } finally {
      this.sending = false
    }
  }
}
