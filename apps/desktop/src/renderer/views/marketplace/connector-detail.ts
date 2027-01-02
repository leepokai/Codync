import type { ConnectStep } from '@shared/analytics'
import { connectSignsIn, needsSignIn, type InstallOption, type InstalledConnector, type MarketConnector } from './market-models.ts'

// What a connector's detail sheet shows and what its Connect does (kit ConnectorDetail.swift, Android
// ConnectorDetailState.kt): read from what is installed and the catalog entry only, so opening it never installs,
// signs in or checks anything.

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

/** `failed`: a Connect on this page failed, so a connector it saved isn't connected yet. */
export function connectorStatus(installed: InstalledConnector | null, option: InstallOption | undefined, failed = false): ConnectorStatus {
  if (installed && needsSignIn(installed)) return { kind: 'needsSignIn' }
  if (installed && !failed) return { kind: 'connected' }
  if (option?.missing) return { kind: 'needsRuntime', runtime: option.missing }
  return { kind: 'notConnected' }
}

/** Whether Connect first shows a choice of where it runs or keys to fill in, rather than connecting at once. */
export const needsSetup = (item: MarketConnector, option: InstallOption | undefined) =>
  item.options.length > 1 || (option?.inputs.length ?? 0) > 0

/**
 * What a Connect tap does: show where it runs and its keys, install, or sign in / finish the saved connector.
 */
export type ConnectAction =
  | { kind: 'setUp' }
  | { kind: 'install'; option: InstallOption }
  | { kind: 'settle'; connector: InstalledConnector }

/**
 * `reinstall`: a Connect on this page installed it and then failed, so the next one installs again (the host keeps the
 * connector it saved unless new values or another way to run it come in). One installed before the page opened is
 * only signed in or checked again, never replaced by the page's way to run.
 */
export function connectAction(item: MarketConnector, installed: InstalledConnector | null, option: InstallOption | undefined, settingUp: boolean, reinstall: boolean): ConnectAction | null {
  if (installed && !reinstall) return { kind: 'settle', connector: installed }
  if (!option) return null
  if (!settingUp && needsSetup(item, option)) return { kind: 'setUp' }
  return { kind: 'install', option }
}

/** `connector_connect_tapped`'s `step`. */
export function tapStep(action: ConnectAction): ConnectStep {
  switch (action.kind) {
    case 'setUp': return 'setup'
    case 'install': return 'install'
    case 'settle': return connectSignsIn(action.connector) ? 'sign_in' : 'install'
  }
}

/** Whether `option`'s required keys all have a value, typed or default. */
export const complete = (option: InstallOption | undefined, values: Record<string, string>) =>
  option !== undefined && option.inputs.every((i) => !i.required || (values[i.name] ?? i.default ?? '') !== '')

/**
 * Whether Connect is off: the way to run needs a runtime the computer lacks, or keys are missing. After a failed
 * try, Connect with nothing typed tries the connector it saved again.
 */
export function connectBlocked(status: ConnectorStatus, option: InstallOption | undefined, values: Record<string, string>, settingUp: boolean, installed: InstalledConnector | null) {
  const retrying = installed !== null && Object.values(values).every((v) => v === '')
  return status.kind === 'needsRuntime' || (settingUp && !complete(option, values) && !retrying)
}

/** `connector_detail_opened`'s `state`. */
export const statusEvent = (status: ConnectorStatus) =>
  ({ connected: 'connected', needsSignIn: 'needs_sign_in', needsRuntime: 'needs_runtime', notConnected: 'not_connected' } as const)[status.kind]
