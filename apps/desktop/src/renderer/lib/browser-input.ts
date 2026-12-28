import type { BrowserInput } from '@shared/models'

/** Keys that type nothing, by the name the page gets; Enter and Tab too. */
const NAMED = new Set([
  'Enter', 'Tab', 'Escape', 'Backspace', 'Delete', 'ArrowLeft', 'ArrowUp', 'ArrowRight', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown',
])

interface KeyPress {
  key: string
  shiftKey: boolean
  metaKey: boolean
  ctrlKey: boolean
  isComposing?: boolean
}

/** What a pressed key is to the page; null for one that types (its text comes by itself) or that the page doesn't get. */
export function pressed(e: KeyPress): BrowserInput | null {
  if (e.isComposing) return null
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') return { type: 'selectAll' }
  if (e.metaKey || e.ctrlKey || !NAMED.has(e.key)) return null
  return e.shiftKey ? { type: 'key', key: e.key, shift: true } : { type: 'key', key: e.key }
}

const moves = (input: BrowserInput) => input.type === 'pointer' && (input.phase === 'move' || input.phase === 'drag')

/** `queue` with `next` behind it. Only the last of several moves counts, and wheel travel adds up, so a slow connection
 * never falls behind. */
export function queued(queue: BrowserInput[], next: BrowserInput): BrowserInput[] {
  const last = queue.at(-1)
  if (last && moves(last) && moves(next)) return [...queue.slice(0, -1), next]
  if (last?.type === 'scroll' && next.type === 'scroll') return [...queue.slice(0, -1), { ...next, dx: last.dx + next.dx, dy: last.dy + next.dy }]
  return [...queue, next]
}
