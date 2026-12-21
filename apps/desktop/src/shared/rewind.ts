import type { Entry } from './models.ts'

/** One of the user's own messages that went out: a rewind can go back to it. */
export function rewindable(entry: Entry): boolean {
  const status = entry.data.status ?? 'sent'
  return entry.kind === 'user' && entry.data.from !== 'host' && !entry.data.mcp && !entry.data.removed && !['queued', 'sending', 'failed'].includes(status)
}

/** The message box after a rewind: the rewound message's text, and after it an unsent draft that was there. */
export function refilled(text: string, draft: string | undefined): string {
  const kept = draft?.trim()
  return kept ? (text ? `${text}\n\n${kept}` : kept) : text
}
