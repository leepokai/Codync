import { loginProfileChoices, type Backend } from '@shared/models'
import { prefs, toggled, usePref } from '../../lib/prefs'
import { useStore } from '../../store/context'

/** The host knows this default login or the user already named it. A blank default profile comes with every agent. */
const hasDefaultLogin = (backend: Backend) => backend.signedIn === true || Boolean(backend.defaultLoginProfile?.name)

export const configuredAgent = (backend: Backend) => hasDefaultLogin(backend) || Boolean(backend.loginProfiles?.length)

/** Which of a visible agent's logins chat can offer. Saved profiles can still be managed while signed out. */
export function chatLogins(backend: Backend): (string | null)[] {
  if (!backend.available) return []
  const profiles = loginProfileChoices(backend, null).map((profile) => profile.id)
  return hasDefaultLogin(backend) && backend.signedIn !== false ? [null, ...profiles] : profiles
}

export function useAgentVisibility() {
  const store = useStore()
  const [hidden, saveHidden] = usePref(prefs.hiddenAgents)
  const key = (agent: string) => JSON.stringify([store.computer.id, agent])
  const isHidden = (agent: string) => hidden.includes(key(agent))
  const backends = store.hello?.backends ?? []
  return {
    visible: backends.filter((agent) => configuredAgent(agent) && !isHidden(agent.id)),
    isHidden,
    setHidden(agent: string, hide: boolean) {
      const current = prefs.hiddenAgents.get()
      const id = key(agent)
      if (current.includes(id) !== hide) saveHidden(toggled(current, id))
    },
  }
}
