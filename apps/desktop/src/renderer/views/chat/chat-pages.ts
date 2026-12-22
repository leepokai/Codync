import type { ChatItem } from './chat-items.ts'

/** How many rows a page of the chat shows. */
export const PAGE = 40

const SEPARATOR = 'sep-'

/**
 * Where the row `id` is in `list`, or -1. A time separator (`sep-<row>`, before that row) that an older page took away,
 * by bringing what was sent less than an hour before it, stands for its row.
 */
export function rowIndex(list: ChatItem[], id: string) {
  const found = list.findIndex((i) => i.id === id)
  if (found >= 0 || !id.startsWith(SEPARATOR)) return found
  const row = id.slice(SEPARATOR.length)
  return list.findIndex((i) => i.id === row)
}

/** Where the shown rows start: at the row `first`, or with the newest `PAGE` rows. */
export function startOf(list: ChatItem[], first: string | null) {
  const found = first ? rowIndex(list, first) : -1
  return found >= 0 ? found : Math.max(0, list.length - PAGE)
}
