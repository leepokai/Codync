import type { WorkStatus } from '@shared/work'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import './work.css'

/** A task's mark: the listening orb in amber, the working orb, a faint ring, a ring, the coral dot. */
export type WorkMark = 'attention' | 'live' | 'waiting' | 'done' | 'failed'

export const WORK_MARK: Record<WorkStatus, WorkMark> = { needsYou: 'attention', working: 'live', waiting: 'waiting', done: 'done', failed: 'failed', stopped: 'failed' }

/** The slot every mark sits in, which work.css's `.work-mark` matches: the needs-you orb's size, the largest. */
const SLOT = 14

/** Needs you and working are the thinking orb, as on the phones (`WorkMark`): amber and listening, grey and working;
 * every other mark is a still dot or ring. All sit in one slot, so a row's title starts at the same place whatever
 * its mark. */
export function WorkDot({ mark }: { mark: WorkMark }) {
  return <span className="work-mark">{markOf(mark)}</span>
}

function markOf(mark: WorkMark) {
  switch (mark) {
    case 'attention':
      return <ThinkingOrb state="listening" size={SLOT} color="var(--warning)" />
    case 'live':
      return <ThinkingOrb size={SLOT - 1} color="var(--secondary)" />
    default:
      return <span className={`work-dot ${mark}`} />
  }
}
