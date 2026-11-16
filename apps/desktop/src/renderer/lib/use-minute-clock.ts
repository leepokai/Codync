import { useEffect, useState } from 'react'

const MINUTE = 60_000

/** The current time, refreshed every minute while `active`, so a countdown keeps moving between host updates. */
export function useMinuteClock(active: boolean): number {
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    if (!active) return
    setNow(Date.now())
    const timer = setInterval(() => setNow(Date.now()), MINUTE)
    return () => clearInterval(timer)
  }, [active])
  return now
}
