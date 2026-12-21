import { randomUUID } from 'node:crypto'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { app } from 'electron'
import { maySendSetupFailure, trackBody, type AnalyticsEvent } from '../shared/analytics'
import { pendingFailure, recoveredProperties } from '../shared/host-setup'
import { identity } from './environment'
import { hostAttached } from './host-attached'
import { baseURL, dataDir, prefs, type HostController, type SetupFailure } from './host-controller'

// `host_setup_failed`, `host_setup_recovered` and `host_install_slow`: the events the desktop app sends to PostHog itself,
// since without a working host there's nothing to report through. Everything else goes through the
// host (docs/features/analytics.md).

/** Write-only project token, the host's (host/src/analytics.rs): safe to ship in public builds. */
const TOKEN = 'phc_rQHvxdSFKnMquPfMjmiMhXhM4tqJ5qCYsWuVEoFxCCWX'
const BATCH_URL = 'https://us.i.posthog.com/batch/'
/** The host's `$os` names. */
const OS: Partial<Record<NodeJS.Platform, string>> = { darwin: 'macos', win32: 'windows', linux: 'linux' }
const ENABLED = 'analyticsEnabled'
const INSTALL_ID = 'analyticsInstallId'
/** The host's own install id (`hostId` in its `hello`), so its failures join the host's events. */
const HOST_ID = 'analyticsHostId'
/** The last reported failure, until the host is seen working again (`PendingFailure`). */
const PENDING = 'hostSetupFailure'
/** This launch, so a recovery says whether the app was opened again since the failure. */
const LAUNCH = randomUUID()

/** `stage` or `stage:reason`, each once per launch. */
const reported = new Set<string>()

/**
 * What the computer owner's host last answered (`hello`, `setAnalytics`): its analytics choice and
 * install id. A `hello` is also the first sign the host works, so it settles a pending failure.
 */
export function noteHostAnswer(url: string, method: string, value: unknown) {
  // Not an SSH computer's host: those reach the window through loopback tunnels too.
  if (url !== baseURL) return
  const answer = value as { analytics?: unknown; enabled?: unknown; hostId?: unknown } | null
  let on: unknown
  if (method === 'hello') on = answer?.analytics
  else if (method === 'setAnalytics') on = answer?.enabled
  if (typeof on === 'boolean' && prefs.get(ENABLED) !== on) prefs.set(ENABLED, on)
  if (method !== 'hello') return
  if (typeof answer?.hostId === 'string' && answer.hostId && prefs.get(HOST_ID) !== answer.hostId) prefs.set(HOST_ID, answer.hostId)
  reportHostSetupRecovered(on === true)
}

/** Once per stage and reason per launch; never from a development run, nor when the owner may have turned analytics off. */
export function reportHostSetupFailure(failure: SetupFailure) {
  const key = failure.reason ? `${failure.stage}:${failure.reason}` : failure.stage
  if (!app.isPackaged || reported.has(key)) return
  if (!maySendSetupFailure(prefs.get(ENABLED), existsSync(join(dataDir, 'codync.db')))) return
  reported.add(key)
  const distinctId = analyticsId()
  prefs.set(PENDING, { stage: failure.stage, reason: failure.reason, distinctId, at: Date.now(), launch: LAUNCH })
  send('host_setup_failed', distinctId, failure)
}

/** An install that worked but kept the window on "Starting the host…" a minute or more (#1275), once per launch. */
export function reportHostInstallSlow(seconds: number) {
  if (!app.isPackaged || reported.has('install_slow')) return
  if (!maySendSetupFailure(prefs.get(ENABLED), existsSync(join(dataDir, 'codync.db')))) return
  reported.add('install_slow')
  send('host_install_slow', analyticsId(), { seconds })
}

/** The host answered after a reported failure: says so once, as whoever the failure was reported as. */
function reportHostSetupRecovered(analyticsOn: boolean) {
  const pending = pendingFailure(prefs.get(PENDING))
  if (!pending) return
  prefs.set(PENDING, null)
  if (app.isPackaged && analyticsOn) send('host_setup_recovered', pending.distinctId, recoveredProperties(pending, LAUNCH, Date.now()))
}

function send(name: 'host_setup_failed' | 'host_setup_recovered' | 'host_install_slow', distinctId: string, props: object) {
  const event = {
    event: name,
    distinct_id: distinctId,
    timestamp: new Date().toISOString(),
    uuid: randomUUID(),
    properties: {
      $lib: 'codync-desktop',
      app_version: app.getVersion(),
      env: identity.environment,
      $os: OS[process.platform] ?? process.platform,
      $process_person_profile: true,
      ...props,
    },
  }
  void fetch(BATCH_URL, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ api_key: TOKEN, batch: [event] }),
    signal: AbortSignal.timeout(10_000),
  }).then(
    (res) => { if (!res.ok) console.warn(`${name}: PostHog answered ${res.status}`) },
    (error: unknown) => console.warn(`${name} not sent`, error),
  )
}

/** The host's install id once it has answered, else a random id for this app install. */
function analyticsId() {
  const host = prefs.get(HOST_ID)
  if (typeof host === 'string') return host
  const saved = prefs.get(INSTALL_ID)
  if (typeof saved === 'string') return saved
  const id = randomUUID()
  prefs.set(INSTALL_ID, id)
  return id
}

/**
 * Sends an event through the host. One from before the host first answered (SSH computers connect while it starts)
 * waits for it; after that it's best effort. Resolves once the host has it (or dropped it), for a caller about to stop
 * the host.
 */
export function track(host: HostController, event: AnalyticsEvent): Promise<void> {
  return hostAttached(host).then(() => host.call('track', trackBody(event))).then(() => {}, () => {})
}
