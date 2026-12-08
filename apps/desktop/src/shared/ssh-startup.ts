import { counted, fill } from './fill.ts'
import type { HostState } from './ipc.ts'
import type { SSHAttachment, SSHMessage, SSHProfile, SSHState, SSHStatus } from './ssh.ts'

export function isSSHConnecting(status: SSHStatus): boolean {
  return status.kind === 'connecting' || status.kind === 'retrying' || status.kind === 'installing'
}

/** Saved remote computers keep their status and recovery controls reachable. */
export function showsChat(host: HostState['kind'], computers: number, ssh: SSHState): boolean {
  return host === 'running' || computers > 0 || ssh.profiles.length > 0
}

/** Statuses here belong to profiles that have not attached a computer yet. */
export function sshSummary(statuses: SSHStatus[], tr: (text: string) => string): string {
  const connecting = statuses.filter(isSSHConnecting).length
  const attention = statuses.filter((s) => s.kind === 'failed' || s.kind === 'notInstalled' || s.kind === 'confirmHostKey').length
  const opening = statuses.filter((s) => s.kind === 'connected').length
  const idle = statuses.filter((s) => s.kind === 'idle').length
  return [
    connecting && counted(tr('%d connecting…'), connecting),
    attention && counted(attention === 1 ? tr('%d needs attention') : tr('%d need attention'), attention),
    opening && counted(tr('%d opening…'), opening),
    idle && counted(tr('%d not connected'), idle),
  ].filter(Boolean).join(' · ')
}

/** The phrase in the app language; what ssh printed stays as written. */
const said = (m: SSHMessage, tr: (text: string) => string) => [fill(tr(m.phrase), m.values ?? {}), m.detail].filter(Boolean).join(' ')

export function sshStatusDetail(status: SSHStatus, attached: boolean, tr: (text: string) => string): string {
  switch (status.kind) {
    case 'idle': return tr('Not connected')
    case 'connecting':
    case 'installing': return tr(status.step)
    case 'retrying': return `${said(status.message, tr)} ${tr('Retrying…')}`
    case 'confirmHostKey': return tr('Confirm host key…')
    case 'connected': return attached ? tr('Connected') : tr('Connected · opening…')
    case 'failed': return said(status.message, tr)
    case 'notInstalled': return tr('Host not installed')
  }
}

const reconnecting = (state: SSHState, profile: SSHProfile) => isSSHConnecting(state.status[profile.id] ?? { kind: 'idle' })

/**
 * The SSH computers the window lists, by computer id: each one with its tunnel up, and each that connected before
 * (its `computerId` remembered) while it reconnects, with no tunnel: that one stays listed, offline, until it's back.
 * Disconnected by the user (`idle`), stopped on something the user has to do, or removed, it goes. Another profile
 * of the same computer never replaces the one whose tunnel is up.
 */
export function sshComputers(state: SSHState): Map<string, { profile: SSHProfile; link: SSHAttachment | null }> {
  const shown = new Map<string, { profile: SSHProfile; link: SSHAttachment | null }>()
  for (const profile of state.profiles) {
    const link = state.attachments.find((a) => a.profileId === profile.id) ?? null
    const id = link?.computer.id ?? profile.computerId
    if (!id) continue
    if (!link && (!reconnecting(state, profile) || shown.get(id)?.link)) continue
    shown.set(id, { profile, link })
  }
  return shown
}

/** The profiles still shown as pending rows: neither listed as a computer nor reconnecting one that's listed. */
export function sshPending(state: SSHState): SSHProfile[] {
  const listed = sshComputers(state)
  const profiles = new Set([...listed.values()].map((c) => c.profile.id))
  return state.profiles.filter((p) => !profiles.has(p.id) && !(p.computerId && listed.has(p.computerId) && reconnecting(state, p)))
}
