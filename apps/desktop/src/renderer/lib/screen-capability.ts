import type { ScreenCapability, ScreenState } from '@shared/models'
import { fill } from '../../shared/fill.ts'

type Tr = (text: string) => string

const SET_UP = 'Set it up on that computer: Settings → Computer access'

/** Why each isn't ready; no full stop, as a row's second line. */
const WHY: Record<string, string> = {
  asksAfterRestart: 'Asks for approval again after each restart',
  noAccessibility: "Can't type saved logins: accessibility is off",
  needsSetup: SET_UP,
  helperNotRunning: SET_UP,
  remoteScreenOff: SET_UP,
  noDisplay: 'This computer has no screen',
  noPortal: "This desktop can't share its screen",
  notOnWindows: 'Not on Windows yet',
  gstreamerMissing: 'Missing package: {name}',
  systemTooOld: 'This system is too old',
  driverMissing: 'Reinstall Codync on that computer',
  helperMissing: 'Reinstall Codync on that computer',
  helperOutdated: 'Update Codync on that computer',
}

export const capability = (s: ScreenState, feature: ScreenCapability['feature']) => s.capabilities.find((c) => c.feature === feature)

function why(s: ScreenState, c: ScreenCapability, tr: Tr): string | null {
  if (c.reason === 'remoteScreenOff' && s.platform === 'macos') return tr('Turn on Remote screen on that Mac')
  const text = c.reason ? WHY[c.reason] : undefined
  return text ? fill(tr(text), { name: c.detail ?? 'GStreamer' }) : null
}

/** `why` as a sentence of its own. */
export function whySentence(s: ScreenState, c: ScreenCapability, tr: Tr): string | null {
  const sentence = why(s, c, tr)
  return sentence && fill(tr('{sentence}.'), { sentence })
}

/** A computer's row for `feature`: how it is (a phrase to translate), and why when it isn't ready (translated). `null`
 * from a host that doesn't say. */
export function capabilityRow(s: ScreenState, feature: ScreenCapability['feature'], tr: Tr): { value: string; why: string | null } | null {
  const c = capability(s, feature)
  if (!c) return null
  // Switched off is a choice, not something missing.
  if (feature === 'remoteScreen' && !s.enabled && c.level !== 'unsupported') return { value: 'Off', why: null }
  if (c.level === 'full') return { value: 'Ready', why: null }
  return { value: c.level === 'partial' ? 'Partial' : 'Not available', why: why(s, c, tr) }
}

/** What keeps the screen from being viewed when no setup on that computer can fix it. */
export function viewingImpossible(s: ScreenState, tr: Tr): string | null {
  const c = capability(s, 'remoteScreen')
  return c?.level === 'unsupported' && (!c.reason || WHY[c.reason] !== SET_UP) ? whySentence(s, c, tr) : null
}

const USE = 'Let this bot see the screen and use the mouse and keyboard.'

/** What *Use the computer* does on this computer, or what it needs first, translated. */
export function computerUseNote(s: ScreenState, tr: Tr): string {
  const c = capability(s, 'computerUse')
  if (!c) return tr(s.computerUse ? USE : 'Let this bot use apps. On that computer, open Codync → Settings → Computer access to set up permissions first.')
  const sentence = whySentence(s, c, tr)
  if (c.level === 'partial') return [tr(USE), sentence].filter(Boolean).join(' ')
  if (c.level === 'unsupported') {
    return c.reason === 'remoteScreenOff' && s.platform === 'macos' ? tr('Turn on Remote screen on that Mac first.') : sentence ?? tr('Not available')
  }
  if (!s.enabled && capability(s, 'remoteScreen')?.level !== 'unsupported') {
    return tr('Let this bot see the screen and use the mouse and keyboard, even with Remote screen off.')
  }
  const watchable = s.enabled && s.connected && s.capture
  return tr(watchable ? 'Let this bot see the screen and use the mouse and keyboard. You can watch and take over from your phone.' : USE)
}

/** *Use the computer* can't be turned on: this computer can't do it at all. */
export function computerUseImpossible(s: ScreenState): boolean {
  const c = capability(s, 'computerUse')
  return c?.level === 'unsupported' && ['noDisplay', 'noPortal', 'systemTooOld'].includes(c.reason ?? '')
}
