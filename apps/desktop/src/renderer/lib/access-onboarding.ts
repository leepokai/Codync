import type { AccessPage, ComputerAccessStep } from '../../shared/computer-access'
import type { ScreenState } from '../../shared/models'
import { trNow } from './tr-now.ts'

export function accessPageReady(page: AccessPage, step: ComputerAccessStep, screen: ScreenState | null): boolean {
  if (!screen || step === 'host' || step === 'unavailable') return false
  switch (page) {
    case 'helper': return screen.enabled && screen.connected && !['enable', 'helper', 'background'].includes(step)
    case 'capture': return screen.capture
    case 'input': return screen.input
    case 'portal': return screen.capture && screen.input
    case 'control': return step === 'ready'
    case 'star': return false
  }
}

/** Where setup picks up after the app reopened in the middle of it (System Settings' Quit & Reopen after a grant):
 * the page it was on, or the first page after it still missing its permission. `null` until the helper has sent its
 * status (its `platform`; Windows has no helper and is `ready` at once): it reads as connected before that, with
 * every permission still missing. */
export function resumedPage(pages: AccessPage[], saved: AccessPage, step: ComputerAccessStep, screen: ScreenState | null): AccessPage | null {
  if (!screen || !['capture', 'input', 'portal', 'ready'].includes(step) || (step !== 'ready' && !screen.platform)) return null
  const from = pages.indexOf(saved)
  return pages.find((page, i) => i >= from && !accessPageReady(page, step, screen)) ?? saved
}

/** Only list permissions that can actually be granted on this desktop. */
export function accessPages(platform: string): { id: AccessPage; label: string }[] {
  if (platform === 'win32') return [{ id: 'control', label: trNow('Computer control') }, { id: 'star', label: trNow('GitHub Star') }]
  return [
    { id: 'helper', label: 'Codync Screen' },
    ...(platform === 'darwin'
      ? [{ id: 'capture' as const, label: 'Screen recording' }, { id: 'input' as const, label: 'Control apps' }]
      : [{ id: 'portal' as const, label: 'Screen sharing & control' }]),
    { id: 'star', label: 'GitHub Star' },
  ]
}
