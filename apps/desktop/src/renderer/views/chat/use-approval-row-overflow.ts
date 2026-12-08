import { useEffect, useRef } from 'react'
import { reportApprovalOutcomeOverflow } from '../../store/analytics'
import { approvalRowOverflow, type ApprovalRowLayout } from './approval-row-layout'

/** Measures one settled approval row while it is visible and reports the fixed layout's failure once per app session. */
export function useApprovalRowOverflowReport(layout: ApprovalRowLayout) {
  const rowRef = useRef<HTMLButtonElement>(null)
  const endRef = useRef<HTMLElement>(null)
  const chevronRef = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const row = rowRef.current
    const end = endRef.current
    const chevron = chevronRef.current
    if (!row || !end || !chevron) return
    const check = () => {
      if (approvalRowOverflow(
        row.getBoundingClientRect(),
        end.getBoundingClientRect(),
        chevron.getBoundingClientRect(),
        { scrollWidth: row.scrollWidth, clientWidth: row.clientWidth },
      )) reportApprovalOutcomeOverflow(layout)
    }
    check()
    const observer = new ResizeObserver(check)
    for (const el of [row, end, chevron]) observer.observe(el)
    return () => observer.disconnect()
  }, [layout])
  return { rowRef, endRef, chevronRef }
}
