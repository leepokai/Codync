export interface TunnelHealth {
  computerId?: string
}

/**
 * How long a new tunnel may take to answer, its ssh signing in included, and one question of it. A question crosses the
 * link twice (ssh opens the channel, then asks), so a jump host makes even a working tunnel take seconds (#1538).
 */
const LIMITS = { tunnelMs: 60_000, questionMs: 10_000, pauseMs: 250 }

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

/** `/health` at `baseURL`; null when nothing answers in time, or once `ended`. */
async function ask(baseURL: string, ended: () => boolean, limits: typeof LIMITS): Promise<TunnelHealth | null> {
  const question = new AbortController()
  const timeout = setTimeout(() => question.abort(), limits.questionMs)
  // A tunnel the user disconnected, or whose ssh exited, isn't waited for.
  const watch = setInterval(() => ended() && question.abort(), limits.pauseMs)
  try {
    const res = await fetch(`${baseURL}/health`, { signal: question.signal })
    return res.ok ? ((await res.json()) as TunnelHealth) : null
  } catch {
    return null
  } finally {
    clearTimeout(timeout)
    clearInterval(watch)
  }
}

/** Waits for the host behind a tunnel to answer; null once the tunnel `ended` or its time is up. */
export async function tunnelHealth(baseURL: string, ended: () => boolean, limits = LIMITS): Promise<TunnelHealth | null> {
  const until = Date.now() + limits.tunnelMs
  while (!ended() && Date.now() < until) {
    const health = await ask(baseURL, ended, limits)
    if (health) return health
    await sleep(limits.pauseMs)
  }
  return null
}
