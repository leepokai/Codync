import type { FloatingResizeDirection } from '@shared/floating-window'

/** What a press on the floating window's bar must not start a drag from: its own controls. */
export const WINDOW_DRAG_IGNORE = 'button, input, textarea, select, a, [data-no-drag]'

/**
 * Whether a pointer press at `target` starts moving the floating window. A press on a button, a field or anything
 * marked `data-no-drag` stays a press: the close button must close on the first click, not be swallowed by a drag.
 */
export function startsWindowDrag(target: unknown): boolean {
  const element = target as { closest?: (selector: string) => unknown } | null
  if (!element || typeof element.closest !== 'function') return true
  return element.closest(WINDOW_DRAG_IGNORE) === null
}

/**
 * Whether a pointer gesture (`move` on the titlebar or `resize` on the corner handle) may begin.
 * Only `move` ignores interactive controls inside the titlebar; `resize` always starts from its dedicated handle.
 */
export function startsWindowGesture(kind: 'move' | 'resize' | FloatingResizeDirection, target: unknown): boolean {
  if (kind !== 'move') return true
  return startsWindowDrag(target)
}

/** The resize handle's direction, from `data-resize`. */
export function resizeDirectionOf(target: unknown): FloatingResizeDirection | null {
  const element = target as { closest?: (selector: string) => unknown } | null
  const handle = element?.closest?.('[data-resize]') as { dataset?: { resize?: string } } | null
  const direction = handle?.dataset?.resize
  return direction === 'n' || direction === 's' || direction === 'e' || direction === 'w'
    || direction === 'ne' || direction === 'nw' || direction === 'se' || direction === 'sw'
    ? direction
    : null
}

/** Whether a key press closes the floating window: Escape, unless an input method is composing. */
export function closesSideAskOnKey(key: string, isComposing: boolean): boolean {
  return key === 'Escape' && !isComposing
}
