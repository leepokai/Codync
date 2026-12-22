import { useLayoutEffect, useRef } from 'react'
import { reportApprovalOutcomeOverflow, type ApprovalRow } from '../../store/analytics'

/**
 * A settled approval line's ref: once it is laid out, and again when its outcome changes, it is measured a single time
 * (no observer), and content wider than the line (an outcome that didn't shorten to an ellipsis) is reported.
 */
export function useRequestLineOverflow(row: ApprovalRow, outcome: string) {
  const ref = useRef<HTMLButtonElement>(null)
  useLayoutEffect(() => {
    const line = ref.current
    if (line && line.scrollWidth > line.clientWidth + 1) reportApprovalOutcomeOverflow(row)
  }, [row, outcome])
  return ref
}
