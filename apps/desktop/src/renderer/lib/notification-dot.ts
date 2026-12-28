// Where the notification dots show (docs/design/notification-dots.md): a thread row's one mark at its end, and the
// one dot of a rail entry or a folded heading. Only threads the user started notify; one a bot started shows nothing,
// or with *Show bot threads' status* on its plain status mark, with no seen or unseen state.

import { topDot, type Dot } from '../../shared/dot.ts'
import type { WorkTask } from '../../shared/work.ts'

/** A thread row's mark at its end: one of the dots (`failedSeen`: the coral dimmed, a failure already looked at),
 * working, waiting, or nothing (done, seen). */
export type ThreadMark = Dot | 'failedSeen' | 'working' | 'waiting' | null

type Marked = Pick<WorkTask, 'status' | 'origin' | 'dot'>

type Row = { task: Marked; shown: boolean }

/** What a thread's row shows at its end. A thread a bot started shows nothing unless `shown` (its computer's *Show
 * bot threads' status*, `ThreadRowOf.shown`); then its plain mark: coral when failed or stopped, never dimmed, nothing
 * when done. Needs you is amber until answered and working stays working; otherwise a thread the user started shows
 * its dot while unseen (the ink for a reply or done, coral for failed or stopped), then nothing once done and the
 * dimmed coral once failed or stopped. */
export function threadMark({ task, shown }: Row): ThreadMark {
  if (!shown) return null
  if (task.status === 'needsYou' || task.dot === 'needsYou') return 'needsYou'
  if (task.status === 'working') return 'working'
  // Only a thread the user started has a dot (`normalizeWork`).
  if (task.dot) return task.dot
  switch (task.status) {
    case 'waiting':
      return 'waiting'
    case 'failed':
    case 'stopped':
      return task.origin === 'user' ? 'failedSeen' : 'failed'
    default:
      return null
  }
}

/** The Threads rail entry's dot: the highest of the threads the user started (the only ones with a dot), none when
 * all are seen. */
export const threadsDot = (tasks: Iterable<Pick<WorkTask, 'dot'>>): Dot | null => topDot([...tasks].map((t) => t.dot))

/** The status marks a folded heading takes from its rows, highest first (a row that needs the user with its status
 * shown is under Needs you, never in a group). */
const HEADING_MARKS: ThreadMark[] = ['failed', 'working']

/** A folded group heading's mark and the row it comes from: the highest dot of the threads the user started in it,
 * else the highest status mark its rows show (failed or stopped, then working; a bot-started thread's only while shown),
 * else nothing. Never a failed thread's mark as a fallback: one nobody can clear would stay for good. */
export function foldedGroupMark<R extends Row>(rows: R[]): { mark: ThreadMark; from: R } | null {
  for (const dot of ['needsYou', 'failed', 'unread'] as const) {
    const from = rows.find((r) => r.task.dot === dot)
    if (from) return { mark: dot, from }
  }
  for (const mark of HEADING_MARKS) {
    const from = rows.find((r) => threadMark(r) === mark)
    if (from) return { mark, from }
  }
  return null
}

/** The Bots rail entry's dot, a folded section's or a folded computer's: the highest of their bots' chats. */
export const chatsDot = (bots: Iterable<{ dot: Dot | null }>): Dot | null => topDot([...bots].map((b) => b.dot))
