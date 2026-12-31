import type { Login } from '../../../shared/fallbacks.ts'
import { hasDefaultLogin, loginProfileChoices, type Backend, type ModelPick } from '../../../shared/models.ts'

/** One entry of the model panel's rail: an agent on one of its logins, named on hover, its login's initials on a badge.
 *  `login`: its login profile's name, for a login beside the agent's default one; `note`: why it can't answer now
 *  ("Usage resets 3:00 PM"), said on hover; `disabled`: it can't be picked now;
 *  `pick`: runs on it, on `model` where one was picked with it (`ModelPicker`'s `browses`). */
export interface Seat { key: string; backend: string; loginProfile?: string | null; name: string; badge?: string; login?: string; note?: string; on: boolean; disabled?: boolean; pick: (model?: ModelPick) => void }

/** The initials a login's badge shows. */
export const initials = (name: string) => name.split(/[\s@._-]+/).filter(Boolean).slice(0, 2).map((w) => w[0]).join('').toUpperCase()

/** An agent as the pickers name it: one that can't run here says why, as its card under Marketplace does (`AgentCard`).
 *  An older host leaves `installed` out of an agent it doesn't have. */
function pickerName(b: Backend, tr: (text: string) => string): string {
  if (b.available) return b.name
  if (b.installed !== true && b.curated === true) return tr(`${b.name} (not installed)`)
  if (b.node === 'missing') return tr(`${b.name} (needs Node.js)`)
  return tr(b.installed === true ? `${b.name} (can't run yet)` : `${b.name} (not installed)`)
}

/**
 * Every login of `backends` as the rail's seats, `on` the one in use: each agent's default login, then its login
 * profiles. `logins`: the ones of an agent that can be picked (`null` its default login), when not all can; by default
 * (or when it answers none) the default login while it's there (`hasDefaultLogin`) and the signed-in profiles, with the
 * one in use. An agent without a login has no seat: Marketplace lists it, to sign in to.
 */
export function loginSeats({ backends, on, pick, tr, logins, note }: {
  backends: Backend[]
  on: Login
  pick: (backend: Backend, loginProfile: string | null, model?: ModelPick) => void
  tr: (text: string) => string
  logins?: (backend: Backend) => (string | null)[] | undefined
  /** What a login says on hover while it can't answer (its rest), already in the app's language. */
  note?: (login: Login) => string | null
}): Seat[] {
  return backends.flatMap((b) => {
    const current = b.id === on.backend ? on.loginProfile ?? null : undefined
    const ids = logins?.(b) ?? [...(current === null || hasDefaultLogin(b) ? [null] : []), ...loginProfileChoices(b, current ?? null).map((p) => p.id)]
    const agent = pickerName(b, tr)
    return ids.map((id) => {
      const login = id
        ? b.loginProfiles?.find((p) => p.id === id)?.name ?? tr('New login profile')
        : b.loginProfiles ? b.defaultLoginProfile?.name ?? tr('Default login profile') : null
      const said = note?.({ backend: b.id, loginProfile: id })
      return {
        key: `${b.id}/${id ?? ''}`,
        backend: b.id,
        loginProfile: id,
        name: login ? `${agent} · ${login}` : agent,
        badge: id && login ? initials(login) : undefined,
        ...(id && login ? { login } : {}),
        ...(said ? { note: said } : {}),
        on: current === id,
        pick: (model) => pick(b, id, model),
      }
    })
  })
}

/**
 * The seats a chat or a new thread can run on now (`loginSeats`): the installed agents, each on its signed-in logins,
 * with the one in use (`on`). `profiles` false (a host that can't start a thread on a login) keeps each agent to its
 * default login, and `on`'s to its own.
 */
export function readySeats({ backends, on, pick, tr, note, profiles = true }: Omit<Parameters<typeof loginSeats>[0], 'logins'> & { profiles?: boolean }): Seat[] {
  return loginSeats({
    backends: backends.filter((b) => b.available || b.id === on.backend), on, pick, tr, note,
    logins: (b) => {
      if (profiles) return undefined
      if (b.id === on.backend) return [on.loginProfile ?? null]
      return hasDefaultLogin(b) ? [null] : []
    },
  })
}

/** What a chat line calls a login: its agent, with its login profile in brackets ("Claude Code (Work)"), and with the
 *  computer's own login's name when `own` asks for it (which tells two logins of one agent apart). */
export function loginName(backends: Backend[], login: Login, own: boolean, agentName: (backend: string) => string, tr: (text: string) => string): string {
  const backend = backends.find((b) => b.id === login.backend)
  const profile = login.loginProfile
    ? backend?.loginProfiles?.find((p) => p.id === login.loginProfile)?.name ?? tr('New login profile')
    : own ? backend?.defaultLoginProfile?.name ?? tr('Default login profile') : null
  return profile ? `${agentName(login.backend)} (${profile})` : agentName(login.backend)
}
