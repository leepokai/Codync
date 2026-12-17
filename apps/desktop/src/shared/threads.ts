// A thread (host/src/chat/work/): where a task of a bot's box is worked, with its own session (`work.ts`). Its own
// transcript is read from the task's details and never enters a chat.

import { fill } from './fill.ts'
import type { Entry } from './models'

/** A `threadEntry` event: one entry of a thread's transcript. Null for one this app can't read. */
export function parseThreadEntry(raw: Record<string, unknown>): { thread: string; entry: Entry } | null {
  const entry = raw.entry as Entry | undefined
  if (typeof raw.thread !== 'string' || !entry || typeof entry.id !== 'string') return null
  return { thread: raw.thread, entry: { ...entry, data: entry.data ?? {} } }
}

/** The id of a message sent to a thread from here, shown until the host's own entry (same `clientNonce`) replaces it. */
export const localEntryId = (nonce: string) => `local-${nonce}`

/** A thread's messages sent from here that the host hasn't taken yet (on their way, or failed and waiting for Resend or
 * Delete): what its transcript keeps while the thread is closed. */
export const unsentEntries = (entries: Entry[]) => entries.filter((e) => e.data.clientNonce && e.id === localEntryId(e.data.clientNonce) && !e.data.removed)

/** A thread's transcript with more of its entries, oldest first: each entry once, the higher `rev` kept, and a message
 * sent from here gone once the host's entry for it is in. */
export function mergeThreadEntries(held: Entry[], incoming: Entry[]): Entry[] {
  const byId = new Map(held.map((e) => [e.id, e]))
  const updated = new Set<string>()
  for (const e of incoming) {
    const have = byId.get(e.id)
    if (have && (e.rev < have.rev || (e.rev === have.rev && have.data.removed && !e.data.removed))) continue
    byId.set(e.id, e)
    updated.add(e.id)
  }
  for (const id of updated) {
    const entry = byId.get(id)
    const nonce = entry?.data.clientNonce
    if (entry?.kind !== 'user' || !nonce || entry.data.removed || id === localEntryId(nonce)) continue
    const local = byId.get(localEntryId(nonce))
    if (local?.botId === entry.botId) byId.delete(local.id)
  }
  return [...byId.values()].sort((a, b) => a.seq - b.seq)
}

/** What the thread was told (its task, another thread's words, an outside app's): the user didn't type it. */
export const isTold = (e: Entry) => e.kind === 'user' && (e.data.from === 'host' || !!e.data.mcp)

/** The level a turn was really lowered to, as the host says it, in the words the pickers use; null for none (or a word
 * this app doesn't know). */
export const heldLevel = (held: unknown): string | null => (held === 'ask' ? 'Ask' : held === 'auto' ? 'Auto' : null)

/** Which thread wrote a message, through `tr`. A title the host hides never shows. */
export function threadSource(from: NonNullable<Entry['data']['fromThread']>, tr: (s: string) => string): string {
  const app = from.app?.label
  if (from.titleHidden) return app ? fill(tr('From {app}'), { app }) : tr('From another thread')
  return app ? fill(tr("From {app}'s thread {name}"), { app, name: from.title }) : fill(tr('From thread {name}'), { name: from.title })
}

/** Who told the thread `e`, through `tr`; null where nothing says (the host's own words: a new brief). */
function toldBy(e: Entry, tr: (s: string) => string): string | null {
  const { fromThread: from, mcp } = e.data
  if (from) return threadSource(from, tr)
  if (mcp) return fill(tr('From {app}'), { app: mcp.label })
  if (e.data.botReply) return tr('From another bot')
  return e.data.relay ? tr('From the chat') : null
}

const NOT_READ: Record<string, string> = { queued: 'Queued', failed: 'Failed to send', cancelled: 'Not sent — stopped' }

/** The small line over a quote in a thread: who wrote it, the level its turn was lowered to, and that the thread hasn't
 * read it, in that order (the phones' `toldLine`); empty for the host's own words. */
export function toldLine(e: Entry, tr: (s: string) => string): string[] {
  const who = toldBy(e, tr)
  if (!who) return []
  const level = heldLevel(e.data.held)
  const unread = NOT_READ[e.data.status ?? '']
  return [who, ...(level ? [fill(tr('Held to {level} for this turn'), { level: tr(level) })] : []), ...(unread ? [tr(unread)] : [])]
}
