import { useCallback, useMemo, useRef, useSyncExternalStore } from 'react'

/** A model object views follow: `changed()` re-renders every view that uses it. */
export class Observable {
  #listeners = new Set<() => void>()
  #version = 0
  #scheduled = false

  /**
   * Coalesced to one notification per microtask, like SwiftUI's batched updates. The version changes at once: a render
   * before the notification already reads the new values, and React must not take it for one where nothing changed (it
   * would drop that render's effects and never run them again).
   */
  protected changed() {
    this.#version++
    if (this.#scheduled) return
    this.#scheduled = true
    queueMicrotask(() => {
      if (this.#scheduled) this.#notify()
    })
  }

  /**
   * Re-renders now, for a value a controlled text field shows: React writes the field's old value back right after
   * `onChange` when the re-render waits, which resets an IME's composition (Korean typed as loose jamo, #761).
   */
  protected changedNow() {
    this.#version++
    this.#notify()
  }

  #notify() {
    this.#scheduled = false
    for (const listener of [...this.#listeners]) listener()
  }

  subscribe = (listener: () => void) => {
    this.#listeners.add(listener)
    return () => void this.#listeners.delete(listener)
  }

  getVersion = () => this.#version
}

/** Re-renders the component when `model` changes; returns it for convenience. */
export function useModel<T extends Observable | null | undefined>(model: T): T {
  useSyncExternalStore(
    model ? model.subscribe : noopSubscribe,
    model ? model.getVersion : zero,
  )
  return model
}

const noopSubscribe = () => () => {}
const zero = () => 0

/**
 * What a window shows of `model`: its version, held while the window is hidden (the screen is off or locked) and
 * read again once it shows.
 */
export function shownVersion(model: Observable) {
  let shown = model.getVersion()
  return {
    subscribe: (listener: () => void) => {
      const stop = model.subscribe(listener)
      document.addEventListener('visibilitychange', listener)
      return () => {
        stop()
        document.removeEventListener('visibilitychange', listener)
      }
    },
    getVersion: () => {
      if (!document.hidden) shown = model.getVersion()
      return shown
    },
  }
}

/**
 * `useModel` for a view that swaps animated elements by itself, with nobody there: it draws nothing while the window is
 * hidden and catches up once it shows. A hidden page has no frames, and Chromium keeps an element removed with a CSS
 * animation until the next one, so a night of swaps ran the notch island out of memory.
 */
export function useShownModel<T extends Observable>(model: T): T {
  const shown = useMemo(() => shownVersion(model), [model])
  useSyncExternalStore(shown.subscribe, shown.getVersion)
  return model
}

/** Re-renders on a change to any of `models` (a list whose length may change). */
export function useModels(models: Observable[]) {
  const key = useRef<{ models: Observable[]; version: number }>({ models, version: 0 })
  key.current.models = models
  useSyncExternalStore(
    useCallback((cb: () => void) => {
      const offs = key.current.models.map((m) => m.subscribe(() => {
        key.current.version++
        cb()
      }))
      return () => offs.forEach((off) => off())
    }, [models.length, ...models]),
    () => key.current.version,
  )
}
