import { useLayoutEffect, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { analytics } from '../../store/analytics'
import { CallGuard, type ComposerButton } from './call-guard'

/** The composer's button behind a `CallGuard`: `act` runs for every press but one that would start a call by accident. */
export function useCallGuard(button: ComposerButton, act: () => void) {
  const [guard] = useState(() => new CallGuard((replaced) => analytics.track({ event: 'call_press_ignored', replaced })))
  useLayoutEffect(() => guard.shows(button), [guard, button])
  return {
    onPointerDown: () => guard.pressBegan(),
    // Dragged off the button while held. A finger lifted off a touchscreen leaves it too, before its click.
    onPointerLeave: (e: PointerEvent) => { if (e.buttons) guard.pressEnded() },
    onKeyDown: (e: KeyboardEvent) => {
      if (e.key !== 'Enter' && e.key !== ' ') return
      // One press acts once: a held Enter would click whatever the button becomes.
      if (e.repeat) e.preventDefault()
      else guard.pressBegan()
    },
    onBlur: () => guard.pressEnded(),
    onClick: () => {
      const acts = button !== 'call' || guard.startsCall()
      guard.pressEnded()
      if (acts) act()
    },
  }
}
