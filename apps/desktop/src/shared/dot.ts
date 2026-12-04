// The one mark every client shows for what is new (host/src/hub/dot.rs, docs/design/notification-dots.md): amber
// while something waits on the user, coral when a thread the user started failed and isn't seen yet, the ink when
// something is unread. Never a count, and only one at a time, in that order.

/** A chat's or a thread's dot (wire `dot`; null for none). */
export type Dot = 'needsYou' | 'failed' | 'unread'

/** The order they win in: the first one that applies shows. */
const PRIORITY: readonly Dot[] = ['needsYou', 'failed', 'unread']

/** The wire's `dot`, null for none or one this app doesn't know. */
export const parseDot = (raw: unknown): Dot | null => (PRIORITY.includes(raw as Dot) ? (raw as Dot) : null)

/** Whether `dot` goes once the user opens what it is on (the ink and coral); amber waits for an answer. */
export const clearsOnOpen = (dot: Dot | null | undefined): boolean => dot === 'unread' || dot === 'failed'

/** The one dot of several (a folded section, a rail entry): the highest that applies, null with none. */
export function topDot(dots: Iterable<Dot | null | undefined>): Dot | null {
  let top: Dot | null = null
  for (const dot of dots) if (dot && (top === null || PRIORITY.indexOf(dot) < PRIORITY.indexOf(top))) top = dot
  return top
}

/** A bot's chat dot: the host's `dot`, or, from a host before dots (no `dot` key), amber while a card waits, else the
 * ink while something else is unread. A chat is never coral. */
export function chatDot(raw: { dot?: unknown; unread?: number; waiting?: number }): Dot | null {
  if ('dot' in raw) return raw.dot === 'failed' ? null : parseDot(raw.dot)
  const unread = raw.unread ?? 0
  const waiting = raw.waiting ?? 0
  return waiting > 0 ? 'needsYou' : unread > waiting ? 'unread' : null
}
