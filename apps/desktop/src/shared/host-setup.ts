import { hostEnvironmentError } from './environment.ts'

// What the desktop app checks before it attaches to its host, and the `host_setup_failed` category
// each failed check counts as (docs/reference/analytics-events.md). No Electron here, so `node --test` reaches it.

/** Where getting a working host failed. */
export type HostSetupStage = 'missing_binary' | 'install' | 'verify' | 'not_responding' | 'environment'

/**
 * Why a host that should be running couldn't be used (`stage: not_responding`):
 * `no_answer` nothing answers on the port (not started, crashed, blocked); `port_taken` something
 * answers there that isn't a Codync host; `token_unreadable` the host's token file can't be read;
 * `hash_unreadable` this app's own host binary can't be read to compare; `other_build` another
 * build of the host answers, not this app's; `starting` the host answers that it is still starting (many bots take
 * a while), only a failure once that outlasts `STARTING_LIMIT_MS`.
 */
export type NotRespondingReason = 'no_answer' | 'port_taken' | 'token_unreadable' | 'hash_unreadable' | 'other_build' | 'starting'

/** How long the app waits on a host that keeps answering that it is starting before it shows a failure. */
export const STARTING_LIMIT_MS = 5 * 60_000

/** What differs between the running host and this app's: its binary's contents, its path, or both. */
export type BuildMismatch = 'hash' | 'path' | 'both'

/** What the host's `/health` answered. */
export interface Health {
  environment?: string
  ok?: boolean
  computerId?: string
  binaryPath?: string
  binaryHash?: string
  busy?: boolean
  /** When another device asked this computer to update (`installHostUpdate`), if it's still waiting. */
  updateRequested?: number | null
}

/** A health probe: nothing answered, something that isn't a Codync host answered, a host still starting, or a host did. */
export type HealthProbe = { kind: 'none' } | { kind: 'notHost' } | { kind: 'starting' } | { kind: 'host'; health: Health & { computerId: string } }

/** Reads a `/health` response (`null`: nothing answered) as a probe. */
export function healthProbe(status: number | null, body: unknown): HealthProbe {
  if (status === null) return { kind: 'none' }
  const health = body as (Health & { starting?: boolean }) | null
  // The host's port answers `503 {"starting": true}` until its API is ready (host/src/api/startup.rs).
  if (status === 503 && health?.starting === true) return { kind: 'starting' }
  if (status < 200 || status >= 300 || typeof health?.computerId !== 'string' || !health.computerId) return { kind: 'notHost' }
  return { kind: 'host', health: { ...health, computerId: health.computerId } }
}

/** A failed check, with its analytics categories and the message the window shows. */
export interface SetupProblem {
  stage: HostSetupStage
  reason?: NotRespondingReason
  mismatch?: BuildMismatch
  message: string
}

/** This app's own host binary as the app sees it (`null` hash: it couldn't be read). */
export interface OwnBuild {
  hash: string | null
  path: string
}

export interface HostFacts {
  probe: HealthProbe
  environment: 'main' | 'dev'
  port: number
  token: string | null
  tokenPath: string
  /** `null`: a manually started development host (`CODYNC_PORT`), whose build isn't checked. */
  own: OwnBuild | null
  /** Windows paths ignore case. */
  windows: boolean
}

/** Why the host can't be attached, or `null` when it can. */
export function hostProblem(facts: HostFacts): SetupProblem | null {
  const { probe } = facts
  if (probe.kind === 'none') return notResponding('no_answer', "The host isn't responding. See the log for details.")
  if (probe.kind === 'starting') return notResponding('starting', 'The host is still starting. See the log for details.')
  if (probe.kind === 'notHost') {
    return notResponding('port_taken', `Another program answers on port ${facts.port}, not the host. Quit it, then try again.`)
  }
  const mismatch = hostEnvironmentError(facts.environment, probe.health.environment)
  if (mismatch) return { stage: 'environment', message: mismatch }
  if (!facts.token) return notResponding('token_unreadable', `The host is running, but its token (${facts.tokenPath}) can't be read.`)
  if (!facts.own) return null
  const { hash, path } = facts.own
  if (!hash) return notResponding('hash_unreadable', "Couldn't read this app's host to check the one that's running.")
  const build = buildMismatch(probe.health, { hash, path }, facts.windows)
  if (!build) return null
  const running = probe.health.binaryPath ? ` (${probe.health.binaryPath})` : ''
  return {
    ...notResponding('other_build', `Another build of the host${running} is running, not this app's, and it couldn't be replaced. Quit it, then try again.`),
    mismatch: build,
  }
}

const notResponding = (reason: NotRespondingReason, message: string): SetupProblem => ({ stage: 'not_responding', reason, message })

/** How the running host differs from this app's, or `null` when it is this app's. */
function buildMismatch(health: Health, own: { hash: string; path: string }, windows: boolean): BuildMismatch | null {
  const hash = health.binaryHash !== own.hash
  const path = windows ? health.binaryPath?.toLowerCase() !== own.path.toLowerCase() : health.binaryPath !== own.path
  if (hash && path) return 'both'
  if (hash) return 'hash'
  return path ? 'path' : null
}

/** One running build, as a key for which builds the app already tried to replace. */
export const buildKey = (health: Health) => `${health.binaryHash ?? ''}\n${health.binaryPath ?? ''}`

/**
 * How long a `codync-host install` that succeeded took, in seconds, when that was long enough to count as slow (a
 * minute), else `null`: `host_install_slow`. It returns at once once the service starts; until #1275 the Windows
 * service kept the app waiting out the call's 2-minute limit.
 */
export function slowInstallSeconds(ms: number): number | null {
  return ms >= 60_000 ? Math.round(ms / 1000) : null
}

/** A reported `host_setup_failed` the app hasn't seen recover yet, kept in its preferences across launches. */
export interface PendingFailure {
  stage: HostSetupStage
  reason?: NotRespondingReason
  /** Who it was reported as, so `host_setup_recovered` joins it. */
  distinctId: string
  at: number
  /** The app launch that reported it. */
  launch: string
}

/** A saved pending failure, or `null` for anything else (the preferences file is the user's to edit). */
export function pendingFailure(value: unknown): PendingFailure | null {
  const v = value as Partial<PendingFailure> | null
  if (typeof v?.stage !== 'string' || typeof v.distinctId !== 'string' || typeof v.at !== 'number' || typeof v.launch !== 'string') return null
  return v as PendingFailure
}

/** `host_setup_recovered`'s properties: what it recovered from, whether the app was opened again since, and after how long. */
export function recoveredProperties(pending: PendingFailure, launch: string, now: number) {
  return {
    stage: pending.stage,
    ...(pending.reason ? { reason: pending.reason } : {}),
    relaunched: pending.launch !== launch,
    minutes: Math.max(0, Math.round((now - pending.at) / 60_000)),
  }
}
