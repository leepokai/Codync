import { CONTEXT_NEAR_FULL, contextLine, contextPercent, type WorkContext } from '@shared/work'
import { useTr } from '../../lib/use-language'
import './context-ring.css'

const RADIUS = 7
const CIRCUMFERENCE = 2 * Math.PI * RADIUS

/** How full a thread's conversation is, after its pull request in the window's bar (the phones' header ring): a ring
 * with the percent inside, ink while there is room, amber near the window's end. Hovering it says the tokens. */
export function ContextRing({ context }: { context: WorkContext }) {
  const tr = useTr()
  const percent = contextPercent(context)
  const line = contextLine(context, tr)
  return (
    <span className="context-ring" data-near-full={percent >= CONTEXT_NEAR_FULL} title={line} role="img" aria-label={`${tr('Context')}, ${line}`} data-testid="thread-usage">
      <svg width={18} height={18} viewBox="0 0 18 18" aria-hidden>
        <circle className="context-ring-track" cx={9} cy={9} r={RADIUS} />
        <circle className="context-ring-fill" cx={9} cy={9} r={RADIUS} strokeDasharray={`${(CIRCUMFERENCE * percent) / 100} ${CIRCUMFERENCE}`} />
      </svg>
      <span className="context-ring-percent">{percent}</span>
    </span>
  )
}
