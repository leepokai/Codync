import type { UpdateProblem, UpdateState } from './ipc'

/** The one update action every surface offers (Settings, the update card, the menu bar). */
export function updateAction(u: UpdateState): { label: string; enabled: boolean } {
  if (u.installing) return { label: 'Restarting…', enabled: false }
  if (u.staged) return { label: 'Restart to update', enabled: true }
  if (u.downloadPercent !== null) return { label: `Downloading… ${u.downloadPercent}%`, enabled: false }
  if (u.checking) return { label: 'Checking…', enabled: false }
  return { label: u.availableVersion ? `Update to ${u.availableVersion}` : 'Check for updates', enabled: u.supported }
}

/** What every surface says of an update that went wrong: the app's own words for a release that didn't install, the system's for the rest. */
export function problemText(problem: UpdateProblem): string {
  switch (problem.kind) {
    case 'notInstalled': return "The update didn't install. Try again, or download Codync again from codync.dev. Your bots and chats stay."
    case 'mustMove': return "Codync can't update itself where it is now. Move it to the Applications folder, open it there and update again."
    case 'failed': return problem.message
  }
}

/** The Update badge's tooltip: what it does, or that a release didn't install. */
export function updateTip(u: UpdateState): string {
  return u.error && u.error.kind !== 'failed' ? problemText(u.error) : updateAction(u).label
}
