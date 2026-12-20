// Phone/host compatibility: each side names the oldest version of the other it still works
// with (docs/reference/compatibility.md). Mirrors host/src/compat.rs.

import type { VersionRefusal } from './ipc'

/** `version` null: a host that turned the channel's handshake down without saying its version (before 2.58.1). */
export type VersionMismatch =
  | { kind: 'updateApp'; minimum: string }
  | { kind: 'updateHost'; version: string | null; minimum: string }

/** The oldest host this app works with: 2.58.1, the first with the X-Wing channel (remote-relay.md §6.2). */
export const MIN_HOST = '2.58.1'

/** `Codync-App`, sent on every request to the Codync cloud: it keeps an account's cloud computer on a host this app can use. */
export const appHeader = (appVersion: string) => `desktop/${appVersion}; minHost=${MIN_HOST}`

/** `major.minor.patch`, ignoring a leading `v` and any pre-release or build suffix. */
export function parseVersion(version: string): number[] | null {
  let core = version.trim()
  if (core.startsWith('v')) core = core.slice(1)
  core = core.split('-')[0]!.split('+')[0]!
  const parts = core.split('.')
  if (parts.length < 1 || parts.length > 3) return null
  const out: number[] = []
  for (const part of parts) {
    if (!/^[0-9]+$/.test(part)) return null
    out.push(Number(part))
  }
  while (out.length < 3) out.push(0)
  return out
}

/** Which of two versions is newer (`version` − `other`, by their numbers); an unreadable one compares as equal. */
export function compareVersions(version: string, other: string): number {
  const v = parseVersion(version)
  const o = parseVersion(other)
  if (!v || !o) return 0
  for (let i = 0; i < 3; i++) {
    if (v[i]! !== o[i]!) return v[i]! - o[i]!
  }
  return 0
}

/** Whether `version` is below `minimum`; an unreadable version never is. */
export function isBelow(version: string, minimum: string): boolean {
  const v = parseVersion(version)
  const m = parseVersion(minimum)
  if (!v || !m) return false
  for (let i = 0; i < 3; i++) {
    if (v[i]! !== m[i]!) return v[i]! < m[i]!
  }
  return false
}

export function checkVersions(app: string, hostVersion: string, minApp: string | null | undefined): VersionMismatch | null {
  if (minApp && isBelow(app, minApp)) return { kind: 'updateApp', minimum: minApp }
  if (isBelow(hostVersion, MIN_HOST)) return { kind: 'updateHost', version: hostVersion, minimum: MIN_HOST }
  return null
}

/**
 * Which side must update when a computer turns the channel's handshake down (`reject unsupportedVersion`, or a bare
 * close `4400`), as on the phones: one that doesn't say its version is from before 2.58.1 and must update (`known`: its
 * version, if this app heard it before); one that does needs a newer app, from its `minApp` when that is above this
 * app's version, else from its own version.
 */
export function refusalMismatch(app: string, refusal: VersionRefusal, known: string | null): VersionMismatch {
  if (refusal.version === null) return { kind: 'updateHost', version: known, minimum: MIN_HOST }
  const minimum = refusal.minApp && isBelow(app, refusal.minApp) ? refusal.minApp : refusal.version
  return { kind: 'updateApp', minimum }
}
