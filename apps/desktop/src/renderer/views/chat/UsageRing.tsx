import { Action } from '../../components/Primitives'
import { useState } from 'react'
import type { Bot } from '@shared/models'
import { contextLine, planLine, type PlanRing, type WorkTask } from '@shared/work'
import { Sheet } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'
import { ThreadUsage } from './ThreadUsage'
import './usage-ring.css'

const RADIUS = 7
const CIRCUMFERENCE = 2 * Math.PI * RADIUS

/** How much of its plan the account a thread runs on has used, at the end of the thread's status (the phones' header
 * ring): a ring with the percent beside it, ink while there is room, amber near the limit, coral used up, grey with a
 * dashed track while the reading is out of date. Hovering it says the window, then how full the thread's conversation
 * is; a click opens Usage (`ThreadUsage`), the phones' Usage sheet. */
export function UsageRing({ bot, task, plan }: { bot: Bot; task: WorkTask; plan: PlanRing }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const line = planLine(plan, tr)
  const lines = [plan.outOfDate ? `${line} (${tr('Out of date')})` : line, task.context ? `${tr('Context')} ${contextLine(task.context, tr)}` : null]
  const title = lines.filter((l) => l !== null).join('\n')
  return (
    <>
      <Action
        className="usage-ring tw:flex-none tw:inline-flex tw:items-center tw:gap-1 tw:[padding:2px_6px_2px_4px] tw:[border-radius:var(--radius-s)] tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:[background:var(--bubble-agent)] tw:[&_svg]:[transform:rotate(-90deg)]"
        data-level={plan.level}
        data-out-of-date={plan.outOfDate}
        title={title}
        aria-label={`${tr('Usage')}, ${title}`}
        aria-haspopup="dialog"
        data-testid="thread-usage"
        onClick={() => setOpen(true)}
      >
        <svg width={18} height={18} viewBox="0 0 18 18" aria-hidden>
          <circle className="usage-ring-track tw:[fill:none] tw:[stroke-width:2] tw:[stroke:var(--accent-dim)]" cx={9} cy={9} r={RADIUS} />
          <circle className="usage-ring-fill tw:[fill:none] tw:[stroke-width:2] tw:[stroke:currentColor] tw:[stroke-linecap:round] tw:[transition:stroke-dasharray_var(--hover)]" cx={9} cy={9} r={RADIUS} strokeDasharray={`${(CIRCUMFERENCE * plan.percent) / 100} ${CIRCUMFERENCE}`} />
        </svg>
        <span className="usage-ring-percent tw:[font-size:11px] tw:font-semibold tw:tabular-nums">{plan.percent}</span>
      </Action>
      <Sheet open={open} onClose={() => setOpen(false)} width={460} maxHeight={560} dismissOnDim>
        {open ? <ThreadUsage bot={bot} task={task} /> : null}
      </Sheet>
    </>
  )
}
