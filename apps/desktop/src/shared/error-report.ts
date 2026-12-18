// Error tracking: an uncaught error, as the host's loopback `reportError` takes it. The host
// sends it to PostHog with usage analytics (same switch) after cutting paths down; the
// message never leaves this computer (docs/features/analytics.md).

import type { BlockedHresult } from './analytics.ts'

export interface ErrorReport {
  process: 'desktop-main' | 'desktop-renderer'
  /** The error's class (`TypeError`), or what the platform reports (`RendererGone`). */
  type: string
  /** How it was caught: `onerror`, `unhandledrejection`, `uncaught`, `render-process-gone`, … */
  mechanism: string
  /** Only what Electron itself names (a crash reason, a helper's name and exit code, a failed system call and its result code)
   * or a host call's method and status; never an error's message. */
  value?: string
  /** Oldest call first, the failing one last. */
  frames: ReportFrame[]
}

export interface ReportFrame {
  function: string
  file?: string
  line?: number
  column?: number
}

/** `    at fn (file:line:col)` or `    at file:line:col` in a V8 stack. */
const FRAME = /^\s*at (?:(.+?) \()?(.+?):(\d+):(\d+)\)?$/

/** An error that names what failed in words safe to report (a host call's method and status), never its message. */
export interface Reportable {
  readonly reportValue: string
}

const isReportable = (error: Error): error is Error & Reportable => typeof (error as Partial<Reportable>).reportValue === 'string'

export function errorReport(error: unknown, process: ErrorReport['process'], mechanism: string): ErrorReport {
  if (!(error instanceof Error)) return { process, type: 'NonError', mechanism, frames: [] }
  const frames = parseStack(error.stack ?? '')
  return isReportable(error) ? { process, type: error.name, mechanism, value: error.reportValue, frames } : { process, type: error.name, mechanism, frames }
}

/** V8 lists the failing call first; the report wants it last. */
export function parseStack(stack: string): ReportFrame[] {
  const frames: ReportFrame[] = []
  for (const line of stack.split('\n')) {
    const m = FRAME.exec(line)
    if (m) frames.push({ function: m[1] ?? '<anonymous>', file: m[2], line: Number(m[3]), column: Number(m[4]) })
  }
  return frames.reverse()
}

/** Why a window or helper process ended, as Electron gives it. */
export interface GoneDetails {
  reason: string
  exitCode: number
  /** A helper's non-localized name (`network.mojom.NetworkService`), from `child-process-gone`. */
  name?: string
}

/** A helper that ended, with its kind (`GPU`, `Utility`, …, `details.type` of `child-process-gone`). */
export interface GoneHelper extends GoneDetails {
  type: string
}

/**
 * A helper's end that is not worth a report: a GPU process that crashed with exit 34 (Chromium restarting it after
 * the graphics driver lost its context; the app goes on drawing), or a utility helper (the network service) ended
 * while the app quits.
 */
export function goneIsNoise({ type, reason, exitCode }: GoneHelper, quitting: boolean): boolean {
  if (type === 'GPU' && reason === 'crashed' && exitCode === 34) return true
  return type === 'Utility' && quitting
}

/** A signed 32-bit Windows code (NTSTATUS, HRESULT) as PostHog searches it: `0xC0000005`. */
const hex32 = (code: number) => `0x${(code >>> 0).toString(16).toUpperCase()}`

/**
 * `crashed` · the helper · its exit code: a Windows exit code in hex is the NTSTATUS that
 * names the fault (`0xC0000005` an access violation), elsewhere the signal or exit status.
 */
export function goneValue({ reason, exitCode, name }: GoneDetails, platform: string): string {
  const code = platform === 'win32' && exitCode < 0 ? hex32(exitCode) : String(exitCode)
  return [reason, name, `exit ${code}`].filter(Boolean).join(' · ')
}

/**
 * Electron's own text for a toast Windows wouldn't show (`WinAPI: Show failed, ERROR … (HRESULT: -2143420143)`):
 * the step that failed and the HRESULT in hex, so `0x803E0111` (notifications turned off) tells apart from a broken toast.
 * Anything else Electron or the system says is dropped.
 */
export function notificationFailure(error: string): string {
  const hresult = /HRESULT: (-?\d+)/.exec(error)?.[1]
  const step = /^(WinAPI: [A-Za-z ]+? failed|XML: Invalid XML|Creating ScopedHString failed)/.exec(error)?.[1] ?? (error.startsWith('Notification failed') ? 'Toast failed' : 'Other')
  return hresult ? `${step} ${hex32(Number(hresult))}` : step
}

/**
 * HRESULTs that mean Windows settings turned Codync's notifications off, a setting rather than a fault (winerror.h):
 * `WPN_E_NOTIFICATION_DISABLED` (this app's notifications, or all of them) and `WPN_E_NOTIFICATION_TYPE_DISABLED` (its toasts).
 */
const BLOCKED_HRESULTS: readonly BlockedHresult[] = ['0x803E0111', '0x803E0114']
const isBlocked = (code: string | undefined): code is BlockedHresult => BLOCKED_HRESULTS.includes(code as BlockedHresult)

/**
 * What a failed toast does: `blocked` shows the notice in Settings, `report` goes to error tracking. `first` is false
 * once the same failure was seen this run, so each is reported (or counted) once per run.
 */
export type NotificationOutcome = { kind: 'blocked'; hresult: BlockedHresult; first: boolean } | { kind: 'report'; value: string; first: boolean }

/** Sorts a toast Windows wouldn't show; `seen` holds this run's failures and takes this one in. */
export function notificationOutcome(error: string, seen: Set<string>): NotificationOutcome {
  const value = notificationFailure(error)
  const first = !seen.has(value)
  seen.add(value)
  const hresult = /0x[0-9A-F]{8}$/.exec(value)?.[0]
  return isBlocked(hresult) ? { kind: 'blocked', hresult, first } : { kind: 'report', value, first }
}
