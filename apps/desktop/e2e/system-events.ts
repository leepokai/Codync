import type { Browser } from '@playwright/test'
import { execFileSync } from 'node:child_process'

// What the specs that drive the app through macOS System Events (the app menu, the window list) need.

/** The process ID of the app `browser` is attached to (its main process). */
export async function appPid(browser: Browser) {
  const session = await browser.newBrowserCDPSession()
  const { processInfo } = await session.send('SystemInfo.getProcessInfo')
  await session.detach()
  const main = processInfo.find((p) => p.type === 'browser')
  if (!main) throw new Error('The attached app reported no main process.')
  return main.id
}

/**
 * What `osascript` says when the grants are missing: Accessibility (-1719 / -25211, "not allowed assistive access")
 * or Automation of System Events (-1743, "Not authorized to send Apple events"; -1712 when its consent prompt timed out).
 */
const NOT_GRANTED = /-1719|-25211|-1743|-1712|assistive access|not authorized to send apple events/i

let allowed: boolean | undefined

/**
 * Whether this process may drive other apps through System Events, asked once per worker. Without the grants a spec that
 * needs them skips with `ACCESSIBILITY_SKIP` instead of failing; any other error is real. In CI it is never asked: a
 * runner without the grants fails these specs instead of skipping them where nobody looks.
 */
export function systemEventsAllowed(): boolean {
  return (allowed ??= ask())
}

function ask(): boolean {
  if (process.platform !== 'darwin') return false
  if (process.env.CI) return true
  try {
    // A process's windows are what the specs read, and what Accessibility guards (a process's name needs no grant).
    // A consent prompt nobody answers would hold the worker: past the timeout it counts as not granted.
    execFileSync('osascript', ['-e', 'tell application "System Events" to get count of windows of first process'], { encoding: 'utf8', stdio: 'pipe', timeout: 10_000 })
    return true
  } catch (error) {
    const { stderr = '', code } = error as { stderr?: string; code?: string }
    if (code === 'ETIMEDOUT' || NOT_GRANTED.test(`${stderr} ${(error as Error).message}`)) return false
    throw error
  }
}

export const ACCESSIBILITY_SKIP = 'needs macOS Accessibility and Automation of System Events for the process running Playwright: grant them in System Settings › Privacy & Security'
