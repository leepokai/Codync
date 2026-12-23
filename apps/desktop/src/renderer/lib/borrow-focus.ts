const focusEvents = ['blur', 'focusout', 'focus', 'focusin'] as const

/**
 * A menu (`menu`, its selector) borrows the focus from a text field, and the field hears nothing of it, as under a
 * system menu: one that saves, closes or selects its text when the focus moves would do so at every right-click. When
 * something else takes the focus instead of giving it back, the field hears that it lost it.
 */
export function borrowFocus(field: HTMLElement, menu: string) {
  const over = () => focusEvents.forEach((type) => window.removeEventListener(type, hear, true))
  const hear = (event: Event) => {
    if (event.target === field) {
      event.stopImmediatePropagation()
      // The last event of the focus coming back.
      if (event.type === 'focusin') over()
    } else if (event.type === 'focusin' && event.target instanceof Element && !event.target.closest(menu)) {
      over()
      field.dispatchEvent(new FocusEvent('blur'))
      field.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
    }
  }
  focusEvents.forEach((type) => window.addEventListener(type, hear, true))
}
