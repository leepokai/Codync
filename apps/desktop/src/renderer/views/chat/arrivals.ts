import { useRef } from 'react'
import type { ChatItem } from './chat-items'

/** A chat row as `freshArrivals` sees it: its id, and whether it is the reader's own message. */
export interface ArrivingRow {
  id: string
  mine: boolean
}

/**
 * The rows of `rows` not in `seen` that pop in (adding every new id to `seen`): all of them while the list follows the
 * newest, and the reader's own message going in as the newest row even when it doesn't, since sending brings the chat
 * back down to it. Earlier pages and other rows that come in while reading history don't.
 */
export function freshArrivals(seen: Set<string>, rows: ArrivingRow[], following: boolean): string[] {
  const newest = rows[rows.length - 1]
  const fresh: string[] = []
  for (const row of rows) {
    if (seen.has(row.id)) continue
    seen.add(row.id)
    if (following || (row === newest && row.mine)) fresh.push(row.id)
  }
  return fresh
}

/** The reader's own message: a brief the computer told a thread is not (iPhone `ThreadChatView`). */
export function isMine(item: ChatItem): boolean {
  return item.kind === 'entry' && item.entry.kind === 'user' && item.entry.data.from !== 'host'
}

/**
 * Rows that arrived after the list first showed and pop in (`.row-in`, Grok Bot's): those that came while it follows
 * the newest, and the reader's own message sent from anywhere in it (`freshArrivals`).
 */
export function useRowArrivals(items: ChatItem[], following: boolean): Set<string> {
  const seen = useRef<Set<string> | null>(null)
  const fresh = useRef(new Set<string>())
  if (seen.current === null) seen.current = new Set(items.map((i) => i.id))
  const rows = items.map((i) => ({ id: i.id, mine: isMine(i) }))
  for (const id of freshArrivals(seen.current, rows, following)) fresh.current.add(id)
  return fresh.current
}

/** A new row pops in from its bubble's side. */
export function rowIn(item: ChatItem): string {
  return isMine(item) ? 'row-in mine' : 'row-in'
}
