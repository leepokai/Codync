import type { WorkStatus } from '@shared/work'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import './work.css'

/** A task's mark: the listening orb in amber, the working orb, a faint ring, a ring, the coral dot. */
export type WorkMark = 'attention' | 'live' | 'waiting' | 'done' | 'failed'

export const WORK_MARK: Record<WorkStatus, WorkMark> = { needsYou: 'attention', working: 'live', waiting: 'waiting', done: 'done', failed: 'failed', stopped: 'failed' }

/** The orbs' sizes, as the phones' `WorkMark` draws them. The needs-you orb, the largest mark, is also the slot every
 * mark sits in (work.css's `.work-mark`). */
const NEEDS_YOU_ORB = 14
const WORKING_ORB = 13

/** Needs you and working are the thinking orb, as on the phones (`WorkMark`): amber and listening, grey and working;
 * every other mark is a still dot or ring. All sit in one slot, so a row's title starts at the same place whatever
 * its mark. The needs-you mark is named, since only its colour tells it apart. */
export function WorkDot({ mark }: { mark: WorkMark }) {
  const tr = useTr()
  if (mark === 'attention') {
    return (
      <span className="work-mark tw:inline-flex tw:flex-none tw:items-center tw:justify-center tw:w-3.5 tw:h-3.5" role="img" aria-label={tr('Needs you')} title={tr('Needs you')}>
        <ThinkingOrb state="listening" size={NEEDS_YOU_ORB} color="var(--warning)" />
      </span>
    )
  }
  return <span className="work-mark tw:inline-flex tw:flex-none tw:items-center tw:justify-center tw:w-3.5 tw:h-3.5">{mark === 'live' ? <ThinkingOrb size={WORKING_ORB} color="var(--secondary)" /> : <span className={`work-dot tw:flex-none tw:box-border tw:w-2 tw:h-2 tw:rounded-full tw:[&.waiting]:[border:1.5px_solid_var(--tertiary)] tw:[&.done]:[border:1.5px_solid_var(--secondary)] tw:[&.failed]:[background:var(--dot-failed)] ${mark}`} />}</span>
}
