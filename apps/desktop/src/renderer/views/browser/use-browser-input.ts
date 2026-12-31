import { useCallback, useEffect, useRef, useState, type RefObject } from 'react'
import type { BrowserInput, BrowserPicture } from '@shared/models'
import { errorText } from '../../lib/error-text'
import { pressed, queued } from '../../lib/browser-input'
import { buttonName, displayPoint, wheelPixels, type ButtonName } from '../../lib/screen-input'
import type { BotStore } from '../../store/bot-store'

/** Sends what the user does to `id`'s tab, one call after another, and says what went wrong with the last one. */
export function useBrowserSend(store: BotStore, id: string, enabled: boolean) {
  const [error, setError] = useState<string | null>(null)
  const queue = useRef<BrowserInput[]>([])
  const sending = useRef(false)
  useEffect(() => () => { queue.current = [] }, [enabled, store, id])
  const send = useCallback((input: BrowserInput) => {
    if (!enabled) return
    queue.current = queued(queue.current, input)
    if (sending.current) return
    sending.current = true
    void (async () => {
      while (queue.current.length) {
        const inputs = queue.current
        queue.current = []
        try {
          await store.browserInput(id, inputs)
          setError(null)
        } catch (failure) {
          queue.current = []
          setError(errorText(failure))
        }
      }
      sending.current = false
    })()
  }, [store, id, enabled])
  return { send, error }
}

/** Places in the page go out as parts of its picture, from 0 to 1. */
const WHOLE = { width: 1, height: 1 }

/** The mouse over the picture and the keyboard in the hidden field `keys`, while `enabled`. */
export function useBrowserInput({ stage, keys, picture, enabled, send }: {
  stage: RefObject<HTMLDivElement | null>
  keys: RefObject<HTMLTextAreaElement | null>
  picture: BrowserPicture | null
  enabled: boolean
  send: (input: BrowserInput) => void
}) {
  const shown = useRef(picture)
  shown.current = picture
  useEffect(() => {
    const area = stage.current
    const field = keys.current
    if (!enabled || !area || !field) return
    field.focus({ preventScroll: true })
    const stop = new AbortController()
    const { signal } = stop
    let held: ButtonName | null = null
    let last = { x: 0, y: 0 }
    const place = (e: MouseEvent) => {
      const at = shown.current && displayPoint(e.clientX, e.clientY, area.getBoundingClientRect(), shown.current, WHOLE)
      if (at) last = at
      return at
    }
    area.addEventListener('mousedown', (e) => {
      // The picture's own buttons (a page's question) keep their clicks.
      const at = e.target instanceof Element && e.target.closest('button, input') ? null : place(e)
      if (!at || e.button > 2) return
      e.preventDefault()
      field.focus({ preventScroll: true })
      held = buttonName(e.button)
      send({ type: 'pointer', phase: 'down', ...at, button: held, count: Math.min(e.detail || 1, 3) })
    }, { signal })
    window.addEventListener('mousemove', (e) => {
      const at = place(e)
      if (at) send({ type: 'pointer', phase: held ? 'drag' : 'move', ...at, ...(held ? { button: held } : {}) })
    }, { signal })
    window.addEventListener('mouseup', (e) => {
      if (!held) return
      send({ type: 'pointer', phase: 'up', ...(place(e) ?? last), button: held, count: Math.min(e.detail || 1, 3) })
      held = null
    }, { signal })
    area.addEventListener('contextmenu', (e) => e.preventDefault(), { signal })
    area.addEventListener('wheel', (e) => {
      const at = place(e)
      if (!at) return
      e.preventDefault()
      send({ type: 'scroll', ...at, ...wheelPixels(e, area.clientHeight) })
    }, { signal, passive: false })
    const type = (text: string) => {
      if (text) send({ type: 'text', text })
      field.value = ''
    }
    field.addEventListener('keydown', (e) => {
      const input = pressed(e)
      if (!input) return
      e.preventDefault()
      send(input)
    }, { signal })
    field.addEventListener('input', (e) => {
      if (e instanceof InputEvent && !e.isComposing) type(e.inputType === 'insertText' ? (e.data ?? '') : '')
    }, { signal })
    field.addEventListener('compositionend', (e) => type(e.data), { signal })
    field.addEventListener('paste', (e) => {
      e.preventDefault()
      type(e.clipboardData?.getData('text/plain') ?? '')
    }, { signal })
    return () => stop.abort()
  }, [enabled, send, stage, keys])
}
