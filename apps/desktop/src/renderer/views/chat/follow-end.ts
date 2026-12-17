import { useLayoutEffect, useRef, type UIEvent } from 'react'
import { scrolledToEnd } from './trace-turns'

/** A scroll box that opens at the end and follows new content there until the reader scrolls up; `toEnd` brings it
 * back (a message the reader sends). */
export function useFollowEnd() {
  const ref = useRef<HTMLDivElement>(null)
  const atEnd = useRef(true)
  useLayoutEffect(() => {
    const el = ref.current
    if (el && atEnd.current) el.scrollTop = el.scrollHeight
  })
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    // Unfolding animates the box open after its contents mount: keep the newest in view through that
    // growth too, not only when React next renders. Watching the child catches the steps themselves growing.
    const resize = new ResizeObserver(() => {
      if (atEnd.current) el.scrollTop = el.scrollHeight
    })
    resize.observe(el)
    if (el.firstElementChild) resize.observe(el.firstElementChild)
    return () => resize.disconnect()
  }, [])
  const onScroll = (e: UIEvent<HTMLDivElement>) => {
    atEnd.current = scrolledToEnd(e.currentTarget)
  }
  const toEnd = () => {
    atEnd.current = true
  }
  return { ref, onScroll, toEnd }
}
