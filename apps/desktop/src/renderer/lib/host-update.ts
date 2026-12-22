import { isBelow, type VersionMismatch } from '../../shared/compat.ts'
import { fill } from '../../shared/fill.ts'
import { trNow } from './tr-now.ts'

/** An update this app asked of a computer that's behind it (`installHostUpdate`). */
export type HostUpdate = { kind: 'requested'; at: number } | { kind: 'failed'; message: string }

/**
 * What the update notice offers for a computer that's behind (iOS `HostUpdateOffer`): `updating`
 * while a request runs; `available` when the computer updates when asked, with `last` a request
 * that didn't (it failed, or the computer never came back updated); `unavailable` when the notice
 * says how to update it on the computer instead.
 */
export type HostUpdateOffer = { kind: 'updating' } | { kind: 'available'; last: HostUpdate | null } | { kind: 'unavailable' }

/** Said when offering an update a computer takes without stopping its bots' work (`hello.keepsWork`). */
const KEEPS_WORK = "Bots and threads won't be interrupted."

/** The Version row's detail in Settings > Updates: with an update waiting on a computer whose bots keep working through it, says
 *  so; otherwise when the app last checked. */
export function appUpdateDetail(availableVersion: string | null, keepsWork: boolean, lastChecked: string | null): string | null {
  return availableVersion && keepsWork ? trNow(KEEPS_WORK) : lastChecked
}

/** How long a requested update may take before the notice offers it again. */
export const HOST_UPDATE_WAIT = 10 * 60_000

export function offerHostUpdate(update: HostUpdate | null, canUpdate: boolean, now = Date.now()): HostUpdateOffer {
  if (update?.kind === 'requested' && now - update.at < HOST_UPDATE_WAIT) return { kind: 'updating' }
  return canUpdate ? { kind: 'available', last: update } : { kind: 'unavailable' }
}

/**
 * Says a cloud computer's update stalled once it has waited `wait` ms behind this app (`note(true)` all along): the cloud's
 * update takes seconds, so one that never lands stops reading as under way (#802). Every change of `note` clears it, so a
 * computer that comes back, or drops the link while it restarts, starts the wait again.
 */
export class CloudUpdateWait {
  #waits: boolean | null = null
  #timer: ReturnType<typeof setTimeout> | null = null
  readonly #onStalled: (stalled: boolean) => void
  readonly #wait: number

  constructor(onStalled: (stalled: boolean) => void, wait = HOST_UPDATE_WAIT) {
    this.#onStalled = onStalled
    this.#wait = wait
  }

  note(waits: boolean) {
    if (waits === this.#waits) return
    this.#waits = waits
    this.stop()
    this.#onStalled(false)
    if (waits) this.#timer = setTimeout(() => this.#onStalled(true), this.#wait)
  }

  stop() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = null
  }
}

/** The words every client uses for a version mismatch (iOS, the TUI and this app). */
export const updateNeededText = {
  /** `cloud`: a Codync Cloud computer, which the cloud updates by itself. */
  title(m: VersionMismatch, host: string, cloud = false) {
    if (m.kind === 'updateApp') return trNow('Update this app')
    return cloud ? trNow('Your cloud computer is updating…') : fill(trNow('Update Codync on {host}'), { host })
  },
  detail(m: VersionMismatch, host: string, os: string | null | undefined, instructions = true, cloud = false) {
    if (m.kind === 'updateApp') {
      return fill(trNow('The app on this computer needs to be {minimum} or newer ({host} requires it).'), { host, minimum: m.minimum })
    }
    if (cloud) return fill(trNow('Your cloud computer is updating to Codync {minimum} or newer; this app reconnects when it is done.'), { minimum: m.minimum })
    // A computer that never said its version (it turned the channel down) is named without one.
    const needs = m.version === null
      ? fill(trNow('{host} needs Codync {version} or newer.'), { host, version: m.minimum })
      : fill(trNow('Codync on {host} is {version}; that computer needs Codync {minimum} or newer.'), { host, version: m.version, minimum: m.minimum })
    return instructions ? `${needs} ${updateNeededText.how(os)}` : needs
  },
  /** A cloud computer whose update never landed (`BotMirror.isCloudUpdateStalled`). */
  cloudStalledTitle() {
    return trNow("Your cloud computer didn't update")
  },
  cloudStalled(minimum: string) {
    return fill(trNow("Your cloud computer hasn't moved to Codync {minimum} or newer yet. This app keeps trying; if it stays like this, use Report an issue in Settings."), { minimum })
  },
  /** How to update Codync on a computer this app can't update; `cloud`: a Codync Cloud computer, which updates by itself. */
  how(os: string | null | undefined, cloud = false) {
    return cloud ? trNow('Codync Cloud updates it before it next sleeps.')
      : os === 'macos' ? trNow('Open Codync on that Mac and choose Check for Updates.')
      : os === 'linux' ? trNow('Run codync-host update there.')
      : trNow('Update Codync on that computer.')
  },
  /** A computer updating at this app's request. */
  updating(host: string) {
    return fill(trNow('Updating Codync on {host}. This takes a few minutes.'), { host })
  },
  /** Why the last update asked of the computer didn't take. */
  notUpdated(last: HostUpdate, host: string) {
    return last.kind === 'failed'
      ? last.message
      : fill(trNow("{name} didn't finish updating. Try again, or update Codync on that computer."), { name: host })
  },
}

/**
 * The Codync row on a computer's card in Settings > Computers (iOS `HostVersionLine`): the version it
 * runs, and an update when one is due, a newer release or a version too old for this app. `detail` is
 * sentences, each its own phrase to translate; `accessory` is a spinner while the computer updates, or
 * the button that asks it to.
 */
export interface HostVersionLine {
  version: string
  detail: string[]
  warns: boolean
  accessory: { kind: 'updating' } | { kind: 'button'; title: string } | null
}

/** `latest` is the latest release the computer found (null while it doesn't know: then no verdict); `cloud`: a Codync Cloud
 *  computer; `keepsWork`: its bots keep working through the update (`hello.keepsWork`). */
export function hostVersionLine(version: string, latest: string | null | undefined, mismatch: VersionMismatch | null,
  offer: HostUpdateOffer, host: string, os: string | null | undefined, cloud = false, keepsWork = false): HostVersionLine {
  const line = (detail: string[], warns = false, accessory: HostVersionLine['accessory'] = null) => ({ version, detail, warns, accessory })
  if (offer.kind === 'updating') return line([updateNeededText.updating(host)], false, { kind: 'updating' })
  const minimum = mismatch?.kind === 'updateHost' ? mismatch.minimum : null
  const available = latest && isBelow(version, latest) ? latest : null
  const due = minimum ? fill(trNow('{host} needs Codync {version} or newer.'), { host, version: minimum }) : available ? fill(trNow('Version {version} is available.'), { version: available }) : null
  if (!due) return line(latest ? [trNow('Up to date')] : [])
  if (offer.kind === 'unavailable') return line([due, updateNeededText.how(os, cloud)], minimum !== null)
  if (offer.last) return line([updateNeededText.notUpdated(offer.last, host)], true, { kind: 'button', title: trNow('Try again') })
  const keeps = keepsWork ? [trNow(KEEPS_WORK)] : []
  return line([due, ...keeps], minimum !== null, { kind: 'button', title: trNow('Update') })
}
