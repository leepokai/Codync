import { useEffect, useRef } from 'react'
import type { ApprovalRow } from '@shared/analytics'
import { approvalOutcomeOverflowSent, reportApprovalOutcomeOverflow } from '../../store/analytics'

/**
 * A settled approval line's ref: once it is drawn, and again when its outcome changes, it is measured a single time
 * (no observer, and not at all once the event went out this session), and content wider than the line (an outcome
 * that didn't shorten to an ellipsis) is reported.
 */
export function useRequestLineOverflow(row: ApprovalRow, outcome: string) {
  const ref = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    const line = ref.current
    if (line && !approvalOutcomeOverflowSent() && line.scrollWidth > line.clientWidth + 1) reportApprovalOutcomeOverflow(row)
  }, [row, outcome])
  return ref
}
