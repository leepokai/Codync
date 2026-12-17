/** A horizontal rectangle as the row measurement uses it, structural so tests need no DOM. */
export type LayoutBox = { x: number; width: number }

/** Which settled approval row is measured. */
export type ApprovalRowLayout = 'single' | 'grouped'

/** True when the outcome or the row's controls physically cross the row instead of truncating inside it. */
export function approvalRowOverflow(row: LayoutBox, end: LayoutBox, chevron: LayoutBox, size: { scrollWidth: number; clientWidth: number }): boolean {
  const rowRight = row.x + row.width
  const endRight = end.x + end.width
  const chevronRight = chevron.x + chevron.width
  return endRight > rowRight + 1 || endRight > chevron.x + 1 || chevronRight > rowRight + 1 || size.scrollWidth > size.clientWidth + 1
}
