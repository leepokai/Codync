import type { Backend } from '../../../shared/models.ts'

export type McpServerState = 'connected' | 'needsAuth' | 'failed' | 'unchecked' | 'disabled'

export interface StateMeta {
  label: string
  tone: 'tertiary' | 'attention' | 'danger'
}

const STATE_META: Record<McpServerState, StateMeta> = {
  connected: { label: 'Connected', tone: 'tertiary' },
  needsAuth: { label: 'Needs authentication', tone: 'attention' },
  failed: { label: 'Failed', tone: 'danger' },
  unchecked: { label: 'Not checked', tone: 'tertiary' },
  disabled: { label: 'Disabled', tone: 'tertiary' },
}

/** State label and tone for a server; unknown states from newer hosts fall back to Not checked. */
export function stateMeta(state: string): StateMeta {
  return (STATE_META as Record<string, StateMeta | undefined>)[state] ?? STATE_META.unchecked
}

/** `picked`, unless that login profile was removed from `backend`. */
export function effectiveProfile(backend: Backend, picked: string): string {
  if (!picked) return ''
  return backend.loginProfiles?.some((p) => p.id === picked) ? picked : ''
}

/** Whether `profile` ('' is the default login) is signed in for account connectors (API key profiles are never asked). */
export function isLoginSignedIn(backend: Backend, profile: string): boolean {
  if (!profile) return backend.signedIn !== false
  const found = backend.loginProfiles?.find((p) => p.id === profile)
  if (!found) return backend.signedIn !== false
  return found.kind === 'apiKey' || found.signedIn
}

/** The login profiles the picker lists: the default login, then the agent's own (API key marked as shared setup only). */
export function loginOptions(backend: Backend, tr: (t: string) => string): { id: string; label: string }[] {
  const defaultLabel = backend.defaultLoginProfile?.name ?? tr('Default login')
  const named = (p: NonNullable<Backend['loginProfiles']>[number]) => {
    const name = p.name ?? p.label ?? p.email ?? tr('New login profile')
    return p.kind === 'apiKey' ? `${name} · ${tr('Shared setup only')}` : name
  }
  return [{ id: '', label: defaultLabel }, ...(backend.loginProfiles ?? []).map((p) => ({ id: p.id, label: named(p) }))]
}
