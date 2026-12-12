import { isBelow } from '../../../shared/compat.ts'
import { needsReconnect as listedNeedsReconnect, needsSignIn, type ConnectorDetails, type InstalledConnector } from './market-models.ts'

// What an installed connector's page and its library row say and what Reconnect does (kit
// InstalledConnectorPage.swift, Android InstalledConnectorPageState.kt, TUI manage/market.rs): read from the
// listing and the host's `connectorDetails`.

/** The Connection card's state. */
export type InstalledStatus =
  | { kind: 'checking' }
  | { kind: 'reconnect'; detail: string }
  | { kind: 'problem'; detail: string }
  | { kind: 'connected' }

/** The sign-in ended (no recorded error) wording. */
export const SIGN_IN_ENDED = 'The sign-in ended. Reconnect so bots can use it.'

/**
 * `details` once it loaded, else the listing `c` (which has no tools check): Reconnect when its sign-in ended or its
 * server refused the key, a problem when its last connection, the page's own check or its request
 * (`requestError`) failed.
 */
export function installedStatus(c: InstalledConnector, details: ConnectorDetails | null, loading: boolean, requestError: string | null = null): InstalledStatus {
  const needsReconnect = details?.needsReconnect ?? listedNeedsReconnect(c)
  const health = details ? details.health : c.health
  if (needsReconnect) return { kind: 'reconnect', detail: health?.error ?? SIGN_IN_ENDED }
  if (loading && !details) return { kind: 'checking' }
  const error = health?.state === 'failed' ? health.error : null
  const problem = details?.error ?? requestError ?? error
  if (problem) return { kind: 'problem', detail: problem }
  return { kind: 'connected' }
}

/** What Reconnect does: sign in again, replace a saved key, or only check again. */
export type ReconnectAction = 'signIn' | 'replaceKey' | 'checkAgain'

/** From the page's `signIn` once loaded; a row goes by what the listing says (its keys, its auth). */
export function reconnectAction(c: InstalledConnector, details: ConnectorDetails | null): ReconnectAction {
  const signIn = details?.signIn ?? (c.auth && c.auth !== 'none' ? 'oauth' : c.keys.length > 0 ? 'key' : 'none')
  if (signIn === 'oauth') return 'signIn'
  return signIn === 'key' ? 'replaceKey' : 'checkAgain'
}

/** The Setup card's "Installed from" phrase. */
export const sourceLabel = (source: ConnectorDetails['source']) =>
  ({ registry: 'MCP Registry', remote: 'Custom URL', local: 'Command on this computer', composio: 'Through Composio' } as const)[source]

/** The Setup card's "Sign-in" phrase. */
export const signInLabel = (signIn: ConnectorDetails['signIn']) =>
  ({ oauth: 'OAuth sign-in', key: 'Saved keys', none: 'No sign-in' } as const)[signIn]

/** The last error worth showing: the recorded one, else the page's own failed check. */
export const lastError = (details: ConnectorDetails | null) => details?.health?.error ?? details?.error ?? null

/** The first host with an installed connector's page (`connectorDetails`) and `needsReconnect` in its listing. */
const CONNECTOR_PAGE_HOST = '2.62.0'

/** Whether the computer's host has the page; an older one answers `unknown method`, so its rows don't open. */
export const hasConnectorPage = (hostVersion: string | undefined) => !!hostVersion && !isBelow(hostVersion, CONNECTOR_PAGE_HOST)

/** A library row's button: Reconnect when the host says so, else the sign-in an older host's listing still asks for. */
export const rowAction = (c: InstalledConnector): 'reconnect' | 'signIn' | null =>
  c.needsReconnect ? 'reconnect' : needsSignIn(c) || c.canSignIn ? 'signIn' : null
