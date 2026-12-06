import { BrowserAuthentication } from './browser-authentication'
import { app, BrowserWindow, ipcMain, shell } from 'electron'
import { identity } from './environment'
import { activate, present } from './headless'
import { PairLinkQueue, urlFromArgv as findURL } from './scheme-urls'

// Browser sign-ins that come back to this app on a custom scheme (ASWebAuthenticationSession's
// job on the iPhone): connector OAuth (`codync://oauth`) and the account (`com.pokai.Codync://callback`).

export const SCHEMES = [identity.scheme, identity.appId]

const browser = new BrowserAuthentication((url) => shell.openExternal(url))
/** The window a sign-in started from, brought back in front when the browser returns. */
let origin: BrowserWindow | null = null

export { AuthenticationEnded } from './browser-authentication'

export function registerSchemes() {
  for (const scheme of SCHEMES) {
    if (process.defaultApp && process.argv[1]) app.setAsDefaultProtocolClient(scheme, process.execPath, [process.argv[1]])
    else app.setAsDefaultProtocolClient(scheme)
  }
  // macOS delivers the URL here; Linux starts a second instance with it in argv.
  app.on('open-url', (event, url) => {
    event.preventDefault()
    handleURL(url)
  })
}

/** The window a `codync://pair` link was opened from, brought forward so its Connect field shows. */
const pairs = new PairLinkQueue(SCHEMES)

/**
 * Lets a pairing link be handled before connector OAuth sees it: `codync://pair` is a computer, not a sign-in
 * callback, and `browser.handleURL` only matches a pending OAuth wait with the same scheme.
 *
 * A link that reached the app before this runs is handed over now: `open-url` fires early on macOS, and a cold
 * start's argv is read as the app starts.
 */
export function registerPairLinks(handler: (url: string) => boolean) {
  pairs.install(handler)
}

/** A link whose handler isn't installed yet waits in `pairs` instead of being dropped. */
/** A URL on one of our schemes reached the app (open-url, or a second instance's argv). */
export function handleURL(url: string) {
  if (pairs.offer(url)) {
    activate()
    return
  }
  if (!browser.handleURL(url) || !origin || origin.isDestroyed()) return
  activate()
  present(origin)
}

export function urlFromArgv(argv: string[]) {
  return findURL(argv, SCHEMES) ?? null
}

/** A URL this process was started with (a cold start, where the shell hands the link to the new process). */
export function launchURL(argv: string[]) {
  return urlFromArgv(argv)
}

export function authenticate(url: string, scheme: string, accept?: (url: string, isCurrent: () => boolean) => Promise<boolean>, window: BrowserWindow | null = null) {
  origin = window
  return browser.authenticate(url, scheme, accept)
}

export function registerAuthIPC() {
  ipcMain.handle('app:authenticate', (e, url: string, scheme: string) => authenticate(url, scheme, undefined, BrowserWindow.fromWebContents(e.sender)))
}
