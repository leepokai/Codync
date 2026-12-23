/**
 * How long a new tunnel gets to answer `/health`: ssh still has to connect, sign in and open its listener (until
 * then a probe is refused at once), then each probe crosses the link twice (channel open, request and reply).
 * Bounded by time, not by a count of probes, so a slow link gets the same time to sign in as a fast one.
 */
export const TUNNEL_DEADLINE_MS = 60_000
/** One probe through the tunnel: long enough for a link with a round trip of a few seconds. */
export const HEALTH_PROBE_TIMEOUT_MS = 10_000
const PROBE_INTERVAL_MS = 250

interface Wait<T> {
  /** One `/health` probe, given its own timeout; null when it got no answer. */
  probe: (timeoutMs: number) => Promise<T | null>
  /** False once ssh exited or the attempt was cancelled. */
  waiting: () => boolean
  now?: () => number
  sleep?: (ms: number) => Promise<void>
}

/** Probes the tunnel until it answers, ssh exits, the attempt is cancelled or the deadline passes. */
export async function waitForTunnel<T>({ probe, waiting, now = Date.now, sleep = (ms) => new Promise((r) => setTimeout(r, ms)) }: Wait<T>): Promise<T | null> {
  const deadline = now() + TUNNEL_DEADLINE_MS
  while (waiting()) {
    const left = deadline - now()
    if (left <= 0) return null
    const answer = await probe(Math.min(HEALTH_PROBE_TIMEOUT_MS, left))
    if (answer) return answer
    await sleep(PROBE_INTERVAL_MS)
  }
  return null
}
