/**
 * A connection attempt's status writer. A disconnected or replaced attempt still runs to its next check: it
 * never writes again (or a disconnected computer would stay on that step) and calls `reportStale` instead.
 */
export const attemptStatus =
  <S>(token: { cancelled: boolean }, write: (status: S) => void, reportStale: () => void) =>
  (status: S) => {
    if (token.cancelled) reportStale()
    else write(status)
  }
