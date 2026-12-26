// Hosts before 2.66.0: goes when MIN_HOST reaches 2.66.0.
//
// Such a host's capsule says how its message stands as `status`, its request names whom it asks by id alone, and what an
// exchange came to is on the message it ended with (`reports`), not an entry of its own, and once more where it came home
// (`conclusion`, which has whom it is `from`). What the chat reads of these goes through here, so the views know only the
// words of today. Read by shape, in either form: a copy kept from before the update has the old one too.

import type { Asked, Conclusion, ConversationLink, EntryData, RoundState } from './models.ts'

const STATES: Record<string, RoundState> = { queued: 'waiting', sent: 'waiting', completed: 'answered', failed: 'failed', cancelled: 'stopped' }

type OldLink = ConversationLink & { status?: string; lead?: string; incoming?: boolean }
type OldHome = { conversation?: string; from?: string; topic?: string | null; text: string; level?: string; failed?: boolean }

/** The capsule an entry is, as either host sends it. */
export function linkFrom({ from, conversation, conversationAnchor, conclusion }: EntryData): ConversationLink | null {
  const home = conclusion as OldHome | undefined
  if (home?.from) return cameHome(home, home.from)
  if (!conversation) return null
  const { status, lead, incoming: _, ...link }: OldLink = conversation
  if (link.state || !status) return conversation
  // What a thread was told: an answer, at the message it answers, or its bot's words, which nobody answers.
  const answers = conversationAnchor && !conversationAnchor.startsWith('exchange:')
  if (from === 'host') return { ...link, brought: true, ...(answers ? { state: STATES[status] } : {}) }
  const work = lead === 'handedOut'
  const state = STATES[status]
  return { ...link, state: work && state === 'answered' ? 'done' : state, ...(work ? { work } : {}) }
}

/** A conclusion in the chat or thread it came home to: whose it is, held to what, and its words where no page has them. */
const cameHome = ({ conversation, topic, text, level, failed }: OldHome, name: string): ConversationLink =>
  ({ id: conversation || null, name, topic, level, state: failed ? 'failed' : 'answered', brought: true, words: text })

/** Whom a message asks, as either host sends it. */
export function askedFrom(request: EntryData['request']): Asked[] {
  const to: Asked[] | string = request?.to ?? []
  return typeof to === 'string' ? [{ id: to }] : to
}

type OldReport = Omit<Conclusion, 'level'> & { level?: string | null; delivery?: 'home' | 'history' }

/** What the exchange that ended with a message came to, which only an older host keeps on it. One that was never handed
 * on (`history`) goes to nobody, and words the message says itself aren't said again. */
export const conclusionsOn = (data: EntryData): Conclusion[] =>
  ((data as { reports?: OldReport[] | null }).reports ?? [])
    .filter(({ text }) => text.trim() !== data.text?.trim())
    .map(({ delivery, to, level, ...said }) => ({ ...said, to: delivery === 'history' ? null : to, level: level ?? 'allow' }))
