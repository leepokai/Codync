import { useLayoutEffect, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { analytics } from '../../store/analytics'
import { CallGuard, type ComposerButton } from './call-guard'

/** The composer's button behind a `CallGuard`: `act` runs for every press but one that would start a call by accident. */
export function useCallGuard(button: ComposerButton, act: () => void) {
  const [guard] = useState(() => new CallGuard((replaced) => analytics.track({ event: 'call_press_ignored', replaced })))
  useLayoutEffect(() => guard.shows(button), [guard, button])
  /** A press begins, and lasts until what `released` tells is let go, wherever the pointer or the focus is by then. */
  const pressBegan = <E extends 'pointerup' | 'pointercancel' | 'keyup'>(ends: readonly E[], released: (e: WindowEventMap[E]) => boolean) => {
    guard.pressBegan()
    const listening = new AbortController()
    for (const end of ends) {
      window.addEventListener(end, (e) => {
        if (!released(e)) return
        listening.abort()
        // The click comes right after, in the same task: only then is the press over.
        setTimeout(() => guard.pressEnded())
      }, { capture: true, signal: listening.signal })
    }
  }
  return {
    onPointerDown: ({ pointerId }: PointerEvent) => pressBegan(['pointerup', 'pointercancel'], (e) => e.pointerId === pointerId),
    onKeyDown: (e: KeyboardEvent) => {
      if (e.key !== 'Enter' && e.key !== ' ') return
      // One press acts once: a held Enter would click whatever the button becomes.
      if (e.repeat) e.preventDefault()
      else pressBegan(['keyup'], ({ key }) => key === e.key)
    },
    onClick: () => {
      const acts = button !== 'call' || guard.startsCall()
      guard.pressEnded()
      if (acts) act()
    },
  }
}
