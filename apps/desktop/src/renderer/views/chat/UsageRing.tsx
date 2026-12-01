import { contextLine, planLine, type PlanRing, type WorkContext } from '@shared/work'
import { useTr } from '../../lib/use-language'
import './usage-ring.css'

const RADIUS = 7
const CIRCUMFERENCE = 2 * Math.PI * RADIUS

/** How much of its plan the account a thread runs on has used, after its pull request in the window's bar (the phones'
 * header ring): a ring with the percent beside it, ink while there is room, amber near the limit, coral used up, grey
 * with a dashed track while the reading is out of date. Hovering it says the window, then how full the thread's
 * conversation is (the phones' Usage sheet). */
export function UsageRing({ plan, context }: { plan: PlanRing; context?: WorkContext }) {
  const tr = useTr()
  const line = planLine(plan, tr)
  const lines = [plan.outOfDate ? `${line} (${tr('Out of date')})` : line, context ? `${tr('Context')} ${contextLine(context, tr)}` : null]
  const title = lines.filter((l) => l !== null).join('\n')
  return (
    <span className="usage-ring" data-level={plan.level} data-out-of-date={plan.outOfDate} title={title} role="img" aria-label={`${tr('Usage')}, ${title}`} data-testid="thread-usage">
      <svg width={18} height={18} viewBox="0 0 18 18" aria-hidden>
        <circle className="usage-ring-track" cx={9} cy={9} r={RADIUS} />
        <circle className="usage-ring-fill" cx={9} cy={9} r={RADIUS} strokeDasharray={`${(CIRCUMFERENCE * plan.percent) / 100} ${CIRCUMFERENCE}`} />
      </svg>
      <span className="usage-ring-percent">{plan.percent}</span>
    </span>
  )
}
