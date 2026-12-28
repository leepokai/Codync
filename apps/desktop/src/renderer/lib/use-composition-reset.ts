import { useRef } from 'react'

/** Where a field's IME composition is: none, under way, or broken and already reported. */
type Composition = 'idle' | 'composing' | 'reported'

/**
 * A text field's composition handlers that call `onReset` once when an IME composition starts over before it ended:
 * the page changed the field's value under it, as a late re-render of a controlled field does (Korean typed as loose
 * jamo, #761).
 */
export function useCompositionReset(onReset: () => void) {
  const state = useRef<Composition>('idle')
  return {
    onCompositionStart: () => {
      if (state.current === 'composing') onReset()
      state.current = state.current === 'idle' ? 'composing' : 'reported'
    },
    onCompositionEnd: () => {
      state.current = 'idle'
    },
  }
}
