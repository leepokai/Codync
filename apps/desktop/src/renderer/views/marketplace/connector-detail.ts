import type { InstallOption, InstalledConnector, MarketConnector } from './market-models'

// What a connector's detail sheet shows (kit ConnectorDetail.swift, Android ConnectorDetail.kt): read from what is
// installed and the catalog entry only, so opening it never installs, signs in or checks anything.

/** The connection's state, as the sheet's card says it. */
export type ConnectorStatus =
  | { kind: 'connected' }
  | { kind: 'needsSignIn' }
  | { kind: 'needsRuntime'; runtime: string }
  | { kind: 'notConnected' }

/** The installed connector the catalog entry `item` became, if any. */
export const installedFor = (item: MarketConnector, installed: InstalledConnector[]) =>
  installed.find((c) => c.registryName === item.name) ?? null

/** The way to run the sheet starts on: the first one this computer can run, else the first. */
export const firstRunnable = (item: MarketConnector) => (item.options.find((o) => !o.missing) ?? item.options[0])?.id ?? ''

export function connectorStatus(installed: InstalledConnector | null, option: InstallOption | undefined): ConnectorStatus {
  if (installed) return installed.auth === 'signedOut' ? { kind: 'needsSignIn' } : { kind: 'connected' }
  if (option?.missing) return { kind: 'needsRuntime', runtime: option.missing }
  return { kind: 'notConnected' }
}

/** Whether Connect first shows a choice of where it runs or keys to fill in, rather than connecting at once. */
export const needsSetup = (item: MarketConnector, option: InstallOption | undefined) =>
  item.options.length > 1 || (option?.inputs.length ?? 0) > 0

/** `connector_detail_opened`'s `state`. */
export const statusEvent = (status: ConnectorStatus) =>
  ({ connected: 'connected', needsSignIn: 'needs_sign_in', needsRuntime: 'needs_runtime', notConnected: 'not_connected' } as const)[status.kind]
