/** A rectangle as the layout measurement uses it, structural so tests need no DOM. */
export type LayoutBox = { x: number; y: number; width: number; height: number }

/** Which part of the bot folder row's fixed layout went wrong. */
export type BotFolderLayoutProblem = 'description' | 'copy' | 'overflow'

/**
 * The bug the row's layout watches for: the path must start below the whole description, end before Copy path,
 * and never make the row wider than its box. One pixel of rounding is not overlap.
 */
export function botFolderLayoutProblem(detail: LayoutBox, path: LayoutBox, copy: LayoutBox, row: { scrollWidth: number; clientWidth: number }): BotFolderLayoutProblem | null {
  if (path.y < detail.y + detail.height - 1) return 'description'
  if (path.x + path.width > copy.x + 1) return 'copy'
  if (row.scrollWidth > row.clientWidth + 1) return 'overflow'
  return null
}
