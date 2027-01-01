import type { UpdateState } from './ipc'
import { MOVE_TO_APPLICATIONS, NOT_INSTALLED } from './update-failure.ts'

/** The one update action every surface offers (Settings, the update card, the menu bar). */
export function updateAction(u: UpdateState): { label: string; enabled: boolean } {
  if (u.installing) return { label: 'Restarting…', enabled: false }
  if (u.staged) return { label: 'Restart to update', enabled: true }
  if (u.downloadPercent !== null) return { label: `Downloading… ${u.downloadPercent}%`, enabled: false }
  if (u.checking) return { label: 'Checking…', enabled: false }
  return { label: u.availableVersion ? `Update to ${u.availableVersion}` : 'Check for updates', enabled: u.supported }
}

/** The Update badge's tooltip: what it does, or that a release didn't install. Another failure is in the system's words, which only Settings shows. */
export function updateTip(u: UpdateState): string {
  return [MOVE_TO_APPLICATIONS, NOT_INSTALLED].find((text) => text === u.error) ?? updateAction(u).label
}
