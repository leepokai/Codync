import { useRef, type FocusEvent, type MouseEvent, type PointerEvent, type SyntheticEvent } from 'react'
import { isBelow } from '../../../shared/compat.ts'

/** The first host that takes a reply to a part of a message (`send`'s `replyPart`). */
const REPLY_PART_HOST = '2.48.1'

/** Whether the computer's host quotes a selected part; an older one drops it and quotes the whole message. */
export function canReplyToPart(hostVersion: string | undefined): boolean {
  return !!hostVersion && !isBelow(hostVersion, REPLY_PART_HOST)
}

/**
 * The text the user selected inside one message (`row`), which a reply then quotes in place of the whole message.
 * Empty when nothing is selected, or the selection reaches outside the message or sits in its own quote.
 */
export function selectedPartIn(row: Element): string {
  const live = liveRange()
  if (!live) return ''
  const within = live.range.commonAncestorContainer
  const element = within instanceof Element ? within : within.parentElement
  if (!element || !row.contains(element) || element.closest('.bubble-quote')) return ''
  return live.selection.toString().trim()
}

/** The page's selection and its first range, unless nothing is selected. */
function liveRange(): { selection: Selection; range: Range } | null {
  const selection = window.getSelection()
  if (!selection || selection.isCollapsed || !selection.rangeCount) return null
  return { selection, range: selection.getRangeAt(0) }
}

/**
 * What is selected in a message when a press starts on it (`keep`, on the row's pointer-down capture): by the time Reply
 * runs, the press may have changed the selection. Tabbing to one of its buttons (`keepFocused`, on the row's focus) reads
 * it there, as no press comes before a keyboard Reply. `part` is what the last of them found.
 */
export function useSelectedPart() {
  const kept = useRef('')
  const keep = (e: SyntheticEvent<HTMLElement>) => {
    // A press in one of the row's menus (drawn elsewhere on the page) keeps what the press that opened it found.
    if (e.currentTarget.contains(e.target as Node)) kept.current = selectedPartIn(e.currentTarget)
  }
  return {
    keep,
    // Only the keyboard's: a press focuses its button after it may have changed the selection.
    keepFocused: (e: FocusEvent<HTMLElement>) => {
      if (e.target instanceof Element && e.target.matches(':focus-visible')) keep(e)
    },
    part: () => kept.current,
  }
}

/** The text selected on the page when it touches `message` (inside it, or a selection running across it and others); empty otherwise. */
export function selectionTouching(message: Element): string {
  const live = liveRange()
  if (!live?.range.intersectsNode(message)) return ''
  const text = live.selection.toString()
  return text.trim() ? text : ''
}

/**
 * What a message's right-click Copy copies in place of the whole message (#758): the selection touching it, read when the
 * press starts (`keep`, on its pointer-down capture), before the right-click itself may select the word under the pointer.
 * A menu opened without a press (the keyboard's menu key) reads it at `take`, never a press's kept one: a press whose menu
 * opened elsewhere (a picture's own menu) or not at all (Control-click off macOS) leaves `kept` behind.
 */
export function useSelectionAtMenu() {
  const kept = useRef<string | undefined>(undefined)
  const selection = useRef('')
  return {
    keep: (e: PointerEvent<HTMLElement>) => {
      // Only a press that opens the menu: right button, or Control-click on macOS.
      if (e.button === 2 || (e.button === 0 && e.ctrlKey)) kept.current = selectionTouching(e.currentTarget)
    },
    take: (e: MouseEvent<HTMLElement>) => {
      const pressed = e.button === 2 || e.ctrlKey
      selection.current = (pressed ? kept.current : undefined) ?? selectionTouching(e.currentTarget)
      kept.current = undefined
    },
    selection: () => selection.current,
  }
}
