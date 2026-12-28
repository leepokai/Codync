/** Opens a `Planning · …` notice's plan thread `planId`: as a tab of the panel beside the chat (`inPanel`, false once
 * the thread has left the bot's work), else on the Threads page (`onPage`). Returns whether the panel took it. */
export function openPlanThread(planId: string, inPanel: ((taskId: string) => boolean) | null, onPage: (() => void) | null): boolean {
  const panel = inPanel?.(planId) ?? false
  if (!panel) onPage?.()
  return panel
}
