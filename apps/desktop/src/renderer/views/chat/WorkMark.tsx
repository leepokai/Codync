import type { WorkStatus } from '@shared/work'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import './work.css'

/** A task's mark: the attention dot, the working orb, a faint ring, a ring, the coral dot. */
export type WorkMark = 'attention' | 'live' | 'waiting' | 'done' | 'failed'

export const WORK_MARK: Record<WorkStatus, WorkMark> = { needsYou: 'attention', working: 'live', waiting: 'waiting', done: 'done', failed: 'failed', stopped: 'failed' }

/** The working orb's size, which work.css's `.work-mark` slot matches. */
const ORB_SIZE = 13

/** Working is the thinking orb, as on the phones (`WorkMark`); every other mark is a still dot or ring. All sit in
 * one slot, so a row's title starts at the same place whatever its mark. */
export function WorkDot({ mark }: { mark: WorkMark }) {
  return (
    <span className="work-mark">
      {mark === 'live' ? <ThinkingOrb size={ORB_SIZE} color="var(--secondary)" /> : <span className={`work-dot ${mark}`} />}
    </span>
  )
}
