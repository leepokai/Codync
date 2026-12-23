import { useLayoutEffect, type KeyboardEvent } from 'react'

// What every Base UI layer (sheet, dialog, menu, popover) shares: the window drag strips stand down under it, and its
// close requests and Escape follow the same rules.

/**
 * A sheet is portaled onto `document.body`, so it is not inside the title-bar drag strips.
 * Electron treats those strips as window drags and ignores whatever is painted on top.
 * While a sheet, dialog, or menu is mounted (its exit animation included), every drag strip stands down.
 */
let overlayDepth = 0
export function SuspendWindowDrag() {
  useLayoutEffect(() => {
    overlayDepth += 1
    document.documentElement.classList.add('overlay-open')
    return () => {
      overlayDepth -= 1
      if (overlayDepth <= 0) {
        overlayDepth = 0
        document.documentElement.classList.remove('overlay-open')
      }
    }
  }, [])
  return null
}

/** Typing in a field that takes every key for something else (the remote screen's keyboard while you control it):
 * Escape is that field's, not the modal's. */
const capturesKeys = (e: Event) => e.target instanceof Element && e.target.closest('[data-captures-keys]') !== null

/**
 * Base UI's open-change for a layer the caller controls: a close request runs `onClose`, unless it is an Escape a
 * key-capturing field keeps (`data-captures-keys`) or the layer can't be dismissed that way.
 */
export function closeRequest(onClose: () => void, allows: (reason: string) => boolean = () => true) {
  return (open: boolean, details: { reason: string; event: Event; cancel: () => void }) => {
    if (open) return
    if (!allows(details.reason) || (details.reason === 'escape-key' && capturesKeys(details.event))) {
      details.cancel()
      return
    }
    onClose()
  }
}

/** The open layer `el` is in: a panel or menu, else a sheet or dialog. What React renders elsewhere but belongs to
 * that layer is portaled in there, as Base UI does with its own nested layers, so a press on it isn't one outside. */
export const layerOf = (el: HTMLElement) => el.closest<HTMLElement>('.anchored, [data-base-ui-portal]') ?? undefined

/** Escape inside a sheet, dialog or menu is that layer's: Base UI closes it from a document listener, after React's
 * handlers have run, so the popup marks the key handled for the layers under it (the artifact viewer, the find bar). */
export const claimEscape = (e: KeyboardEvent<HTMLElement>) => {
  if (e.key === 'Escape' && !capturesKeys(e.nativeEvent)) e.preventDefault()
}
