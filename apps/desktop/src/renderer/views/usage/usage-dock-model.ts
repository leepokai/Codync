import { detailMinWidth, frameInset, railWidth } from '../../../shared/chat-layout.ts'
import type { UsageWindow } from '../../../shared/models.ts'

export const DOCK_WIDTH = 264
export const DOCK_COLLAPSED_WIDTH = 34
export const DOCK_NARROW_WINDOW = 1024
export const DOCK_REFRESH_MS = 60_000

/** Horizontal space left for the dock after the rail, sidebar, and minimum conversation pane. */
export function dockAvailableWidth(windowWidth: number, sidebarWidth: number): number {
  return windowWidth - railWidth - frameInset - sidebarWidth - detailMinWidth
}

/** True when the window or remaining horizontal space beside the conversation cannot fit the expanded dock. */
export function isDockNarrow(windowWidth: number, sidebarWidth: number): boolean {
  if (windowWidth <= 0) return false
  return windowWidth < DOCK_NARROW_WINDOW || dockAvailableWidth(windowWidth, sidebarWidth) < DOCK_WIDTH
}

/** Effective collapsed state combining the saved preference, narrow-width auto-collapse, and manual toggle. */
export function isDockCollapsed(userCollapsed: boolean, narrow: boolean, manualOverride: boolean): boolean {
  return narrow ? !manualOverride : userCollapsed
}

/** True for non-percentage readings (account balances, token counts, unlimited plans) that carry formatted text. */
export function isBalanceWindow(window: Pick<UsageWindow, 'text'>): boolean {
  return Boolean(window.text && window.text.trim().length > 0)
}

/** Runs an immediate usage refresh and repeats on an interval until the returned cleanup runs. */
export function startDockRefresh(refresh: () => void, intervalMs = DOCK_REFRESH_MS): () => void {
  refresh()
  const timer = setInterval(refresh, intervalMs)
  return () => clearInterval(timer)
}
