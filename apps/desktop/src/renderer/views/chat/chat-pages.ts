import type { ChatItem } from './chat-items.ts'

/** How many rows a page of the chat shows. */
export const PAGE = 40

const SEPARATOR = 'sep-'

/**
 * Where the row `id` is in `list`, or -1. An older page may have changed what leads there: a time separator
 * (`sep-<row>`, before that row), gone once something was sent less than an hour before it, stands for its row, and a
 * row that joined earlier ones in one line (a capsule, approvals, a routine's runs) for the line that holds it now.
 */
export function rowIndex(list: ChatItem[], id: string) {
  const found = list.findIndex((i) => i.id === id)
  if (found >= 0) return found
  const row = id.startsWith(SEPARATOR) ? id.slice(SEPARATOR.length) : id
  return list.findIndex((i) => i.id === row || ('entries' in i && i.entries.some((e) => e.id === row)))
}

/** Where the shown rows start: at the row `first`, or with the newest `PAGE` rows. */
export function startOf(list: ChatItem[], first: string | null) {
  const found = first ? rowIndex(list, first) : -1
  return found >= 0 ? found : Math.max(0, list.length - PAGE)
}

/**
 * An earlier page that took away the row the reader was at, so the view falls back to the newest `PAGE` rows (#1385):
 * to Error tracking, with the kind of row it was (`entry`, `routineRuns`, `requests`, …), never its content.
 */
export const earlierPageLostRow = (kind: ChatItem['kind']) =>
  window.codync.app.reportError({ process: 'desktop-renderer', type: 'EarlierPageLostRow', mechanism: 'chat-load-earlier', value: kind, frames: [] })
