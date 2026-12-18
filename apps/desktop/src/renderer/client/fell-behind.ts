import type { StreamStamp } from '@shared/ipc'

/** An event that waited this long for the window: it can't draw as fast as its bots write. */
const FELL_BEHIND = 5_000

/** How long a change waited for the window, and whether it came in while the window was still taking a catch-up in. */
export type FellBehind = { seconds: number; catchUp: boolean }

/**
 * Tells when the window fell behind what a computer sends. The wait runs from the main process's stamp, so neither the
 * catch-up a connection starts with (it comes all at once, and waiting is how it's taken in) nor a sleep may count: a
 * late change is held until one sent after it was taken in comes in on time (only that stamp knows of every wake
 * until the late one arrived: a change sent just before a short sleep still carries the old wake), and is dropped if
 * the computer woke after it was sent.
 */
export class FellBehindWatch {
  private inCatchUp = false
  private catchUpEndedAt = 0
  private held: { sentAt: number; takenAt: number; told: FellBehind } | null = null
  private readonly now: () => number

  constructor(now: () => number = Date.now) {
    this.now = now
  }

  /** A connection opened: what comes until `endCatchUp` is its catch-up. */
  startCatchUp() {
    this.inCatchUp = true
  }

  endCatchUp() {
    this.inCatchUp = false
    this.catchUpEndedAt = this.now()
  }

  /** One event the window takes in now; the change that fell behind, once this one shows it wasn't a sleep. */
  take(stamp: StreamStamp): FellBehind | null {
    if (this.held && stamp.awakeSince > this.held.sentAt) this.held = null
    const now = this.now()
    const late = now - stamp.sentAt
    if (late >= FELL_BEHIND) {
      if (this.inCatchUp || this.held) return null
      const told = { seconds: Math.round(late / 1000), catchUp: stamp.sentAt < this.catchUpEndedAt }
      this.held = { sentAt: stamp.sentAt, takenAt: now, told }
      return null
    }
    if (this.held && stamp.sentAt < this.held.takenAt) return null
    const told = this.held?.told ?? null
    this.held = null
    return told
  }
}
