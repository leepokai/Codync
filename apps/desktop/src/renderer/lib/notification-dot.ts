// Where the notification dots show (docs/design/notification-dots.md): a thread row's one mark at its end, and the
// one dot of a rail entry or a folded heading. Only threads the user started notify; one a bot started shows its
// plain status mark, with no seen or unseen state.

import { topDot, type Dot } from '../../shared/dot.ts'
import type { WorkTask } from '../../shared/work.ts'

/** A thread row's mark at its end: one of the dots (`failedSeen`: the coral dimmed, a failure already looked at),
 * working, waiting, or nothing (done, seen). */
export type ThreadMark = Dot | 'failedSeen' | 'working' | 'waiting' | null

type Marked = Pick<WorkTask, 'status' | 'origin' | 'dot'>

/** What a thread's row shows at its end. Needs you is amber until answered and working stays working, on any thread;
 * otherwise a thread the user started shows its dot while unseen (the ink for a reply or done, coral for failed or
 * stopped), then nothing once done and the dimmed coral once failed or stopped. A thread a bot started: coral when
 * failed or stopped, never dimmed, nothing when done. */
export function threadMark(task: Marked): ThreadMark {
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

/** A folded group heading's mark: the highest dot of the threads the user started in it, else what went wrong in it
 * (its first failed thread's mark), else that something in it works. */
export function foldedGroupMark(tasks: Marked[]): ThreadMark {
  const dot = threadsDot(tasks)
  if (dot) return dot
  const failed = tasks.find((t) => t.status === 'failed')
  if (failed) return threadMark(failed)
  return tasks.some((t) => t.status === 'working') ? 'working' : null
}

/** The Bots rail entry's dot, a folded section's or a folded computer's: the highest of their bots' chats. */
export const chatsDot = (bots: Iterable<{ dot: Dot | null }>): Dot | null => topDot([...bots].map((b) => b.dot))
