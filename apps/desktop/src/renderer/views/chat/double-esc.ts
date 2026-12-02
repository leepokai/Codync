import { useEffect, useRef } from 'react'

/** How close two presses of Esc come to interrupt the running turn. */
export const DOUBLE_ESC_MS = 500

/** Counts presses of Esc: the second within `DOUBLE_ESC_MS` of the first returns true, and starts the count over. */
export function escPresses(): (at: number) => boolean {
  let last: number | null = null
  return (at) => {
    const second = last !== null && at - last <= DOUBLE_ESC_MS
    last = second ? null : at
    return second
  }
}

/**
 * Esc twice in quick succession interrupts the running turn (`interrupt`, as the stop button does) while `running`.
 * A single Esc keeps its own meaning: what a menu, dialog or the message box did with it (`defaultPrevented`, or
 * stopped on its way) still counts as a first press only when nothing took it.
 */
export function useDoubleEsc(running: boolean, interrupt: () => void) {
  const state = useRef({ running, interrupt })
  state.current = { running, interrupt }
  useEffect(() => {
    const press = escPresses()
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.repeat || e.defaultPrevented || e.isComposing) return
      if (press(e.timeStamp) && state.current.running) state.current.interrupt()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
}
