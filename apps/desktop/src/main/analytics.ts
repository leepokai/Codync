import { randomUUID } from 'node:crypto'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { app } from 'electron'
import { maySendSetupFailure, trackBody, type AnalyticsEvent } from '../shared/analytics'
import { AnalyticsQueue } from '../shared/analytics-queue'
import type { CallError } from '../shared/ipc'
import { identity } from './environment'
import { baseURL, dataDir, prefs, type HostController } from './host-controller'

// `host_setup_failed`: the one event the desktop app sends to PostHog itself, since without a
// working host there's nothing to report through. Everything else goes through the host
// (docs/features/analytics.md).

/** Where getting a working host failed. */
export type HostSetupStage = 'missing_binary' | 'install' | 'verify' | 'not_responding' | 'environment'

/** Write-only project token, the host's (host/src/analytics.rs): safe to ship in public builds. */
const TOKEN = 'phc_rQHvxdSFKnMquPfMjmiMhXhM4tqJ5qCYsWuVEoFxCCWX'
const BATCH_URL = 'https://us.i.posthog.com/batch/'
/** The host's `$os` names. */
const OS: Partial<Record<NodeJS.Platform, string>> = { darwin: 'macos', win32: 'windows', linux: 'linux' }
const ENABLED = 'analyticsEnabled'
const INSTALL_ID = 'analyticsInstallId'

const reported = new Set<HostSetupStage>()

/** The computer owner's choice, as its host last answered it (`hello`, `setAnalytics`); unknown until then. */
export function noteAnalyticsSetting(host: HostController, url: string, method: string, value: unknown) {
  // Not an SSH computer's host: those reach the window through loopback tunnels too.
  if (url !== baseURL) return
  const answer = value as { analytics?: unknown; enabled?: unknown } | null
  let on: unknown
  if (method === 'hello') on = answer?.analytics
  else if (method === 'setAnalytics') on = answer?.enabled
  if (typeof on !== 'boolean') return
  const changed = prefs.get(ENABLED) !== on
  if (changed) prefs.set(ENABLED, on)
  if (changed || !on) bufferedHideReports.get(host)?.sync()
}

/** Once per stage per launch; never from a development run, nor when the owner may have turned analytics off. */
export function reportHostSetupFailure(stage: HostSetupStage) {
  if (!app.isPackaged || reported.has(stage)) return
  if (!maySendSetupFailure(prefs.get(ENABLED), existsSync(join(dataDir, 'codync.db')))) return
  reported.add(stage)
  const event = {
    event: 'host_setup_failed',
    distinct_id: installId(),
    timestamp: new Date().toISOString(),
    uuid: randomUUID(),
    properties: {
      $lib: 'codync-desktop',
      app_version: app.getVersion(),
      env: identity.environment,
      $os: OS[process.platform] ?? process.platform,
      $process_person_profile: true,
      stage,
    },
  }
  void fetch(BATCH_URL, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ api_key: TOKEN, batch: [event] }),
    signal: AbortSignal.timeout(10_000),
  }).then(
    (res) => { if (!res.ok) console.warn(`host_setup_failed: PostHog answered ${res.status}`) },
    (error: unknown) => console.warn('host_setup_failed not sent', error),
  )
}

/** A random id for this install, kept in the app's preferences. */
function installId() {
  const saved = prefs.get(INSTALL_ID)
  if (typeof saved === 'string') return saved
  const id = randomUUID()
  prefs.set(INSTALL_ID, id)
  return id
}

type HideEvent = Extract<AnalyticsEvent, { event: 'island_buffered_hide_completion_discarded' }>
type HideReport = ReturnType<typeof hideReport>

function hideReport(event: HideEvent) {
  return { ...trackBody(event), report: { uuid: randomUUID(), timestamp: new Date().toISOString() } }
}

const bufferedHideReports = new WeakMap<HostController, { queue: AnalyticsQueue<HideReport>; sync: () => void }>()

function bufferedHideQueue(host: HostController) {
  const existing = bufferedHideReports.get(host)
  if (existing) return existing.queue
  const queue = new AnalyticsQueue<HideReport>()
  const send = async (report: HideReport, signal: AbortSignal) => {
    try {
      await host.call('track', report, undefined, signal)
    } catch (error) {
      const status = (error as Partial<CallError> | null)?.status
      // Authentication can recover after a token refresh; timeouts and rate limits can clear.
      if (status === undefined || status < 400 || status >= 500 || [401, 408, 425, 429].includes(status)) throw error
    }
  }
  let computerId = host.local?.computerId
  const sync = () => {
    const local = host.local
    const enabled = prefs.get(ENABLED) !== false
    if (!enabled || (local && computerId && local.computerId !== computerId)) queue.clear()
    computerId = local?.computerId ?? computerId
    queue.connect(enabled && host.state.kind === 'running' && local ? send : null)
  }
  host.on('change', sync)
  bufferedHideReports.set(host, { queue, sync })
  sync()
  return queue
}

/** Buffered hide discards retry through the local host; other main-process events are best effort. */
export function track(host: HostController, event: AnalyticsEvent) {
  if (event.event === 'island_buffered_hide_completion_discarded') {
    if (prefs.get(ENABLED) !== false) bufferedHideQueue(host).track(hideReport(event))
    return
  }
  // eslint-disable-next-line no-restricted-syntax -- best effort: a host that is down or restarting drops the event
  host.call('track', trackBody(event)).catch(() => {})
}
