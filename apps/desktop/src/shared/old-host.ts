// Hosts before 2.66.0: goes when MIN_HOST reaches 2.66.0.
//
// Such a host's capsule says how its message stands as `status`, and its request names whom it asks by id alone. What the
// chat reads of either goes through here, so the views know only the words of today. Read by shape, in either form: a
// copy kept from before the update has the old one too.

import type { Asked, ConversationLink, EntryData, RoundState } from './models.ts'

const STATES: Record<string, RoundState> = { queued: 'waiting', sent: 'waiting', completed: 'answered', failed: 'failed', cancelled: 'stopped' }

type OldLink = ConversationLink & { status?: string; lead?: string }

/** A capsule as either host sends it. */
export function linkFrom(raw: ConversationLink): ConversationLink {
  const { status, lead, ...link }: OldLink = raw
  if (link.state || !status) return raw
  const work = lead === 'handedOut'
  const state = STATES[status]
  return { ...link, state: work && state === 'answered' ? 'done' : state, ...(work ? { work } : {}) }
}

/** Whom a message asks, as either host sends it. */
export function askedFrom(request: EntryData['request']): Asked[] {
  const to: Asked[] | string = request?.to ?? []
  return typeof to === 'string' ? [{ id: to }] : to
}
