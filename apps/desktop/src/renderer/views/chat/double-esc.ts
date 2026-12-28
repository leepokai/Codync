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

type Scope = { running: boolean; interrupt: () => void }

/** Every mounted scope, oldest first: a thread open beside its bot's chat comes after the chat. */
const scopes: { current: Scope }[] = []

/** The scope a double Esc stops: the innermost (latest mounted) one with a turn running. */
export function innermostRunning<T extends { running: boolean }>(all: readonly T[]): T | undefined {
  return all.findLast((scope) => scope.running)
}

/**
 * Esc twice in quick succession interrupts the running turn (`interrupt`, as the stop button does) while `running`.
 * A single Esc keeps its own meaning: what a menu, dialog or the message box did with it (`defaultPrevented`, or
 * stopped on its way) still counts as a first press only when nothing took it. With several scopes mounted (a thread
 * open beside its bot's chat), only the innermost one running acts.
 */
export function useDoubleEsc(running: boolean, interrupt: () => void) {
  const state = useRef<Scope>({ running, interrupt })
  state.current = { running, interrupt }
  useEffect(() => {
    const scope = state
    scopes.push(scope)
    const press = escPresses()
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.repeat || e.defaultPrevented || e.isComposing) return
      if (press(e.timeStamp) && innermostRunning(scopes.map((s) => s.current)) === scope.current) scope.current.interrupt()
    }
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('keydown', onKey)
      scopes.splice(scopes.indexOf(scope), 1)
    }
  }, [])
}
