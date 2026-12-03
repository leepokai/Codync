import type { Entry } from './models.ts'
import { isBelow } from './compat.ts'

/** The first host that rewinds a chat (`rewind`, `rewindPoint`). */
const REWIND_HOST = '2.57.2'

/** Whether the computer's host can rewind a chat; an older one has no such method, so nothing offers it. */
export function canRewind(hostVersion: string | undefined): boolean {
  return !!hostVersion && !isBelow(hostVersion, REWIND_HOST)
}

/** One of the user's own messages that went out: a rewind can go back to it. */
export function rewindable(entry: Entry): boolean {
  const status = entry.data.status ?? 'sent'
  return entry.kind === 'user' && entry.data.from !== 'host' && !entry.data.removed && !['queued', 'sending', 'failed'].includes(status)
}

/** The message box after a rewind: the rewound message's text, and after it an unsent draft that was there. */
export function refilled(text: string, draft: string | undefined): string {
  const kept = draft?.trim()
  return kept ? (text ? `${text}\n\n${kept}` : kept) : text
}
