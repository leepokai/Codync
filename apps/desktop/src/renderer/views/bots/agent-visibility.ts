import { useEffect } from 'react'
import { agentLogins } from '@shared/fallbacks'
import { isGroup, type Backend } from '@shared/models'
import { prefs, toggled, usePref } from '../../lib/prefs'
import { useStore } from '../../store/context'

export function useAgentVisibility() {
  const store = useStore()
  const [hidden, saveHidden] = usePref(prefs.hiddenAgents)
  const [known, saveKnown] = usePref(prefs.knownDefaultAgentLogins)
  const computer = store.computer.id
  const backends = store.hello?.backends
  const key = (agent: string) => JSON.stringify([computer, agent])
  const isHidden = (agent: string) => hidden.includes(key(agent))

  useEffect(() => {
    const previous = prefs.knownDefaultAgentLogins.get()
    const confirmed = (backends ?? []).filter((b) => b.signedIn === true).map((b) => JSON.stringify([computer, b.id]))
    const added = confirmed.filter((id) => !previous.includes(id))
    if (added.length) saveKnown([...previous, ...added])
  }, [backends, computer, saveKnown])

  // Some CLIs report no sign-in status after restart. Keep saved bot choices from before this desktop knew about them.
  const savedDefaults = new Set([...store.bots.values()].flatMap((bot) => {
    if (bot.plain || bot.conversation || isGroup(bot)) return []
    // A fresh host gives its unused lead a backend even when no CLI login was configured.
    const head = bot.lead && !bot.lastMessage ? [] : [bot]
    const picks = [...head, ...bot.fallbacks, ...(bot.threadAgent ? [bot.threadAgent] : []), ...(bot.threadFallbacks ?? [])]
    return picks.filter((pick) => !pick.loginProfile).map((pick) => pick.backend)
  }))
  const hasDefault = (b: Backend) =>
    b.signedIn === true || Boolean(b.defaultLoginProfile?.name) || known.includes(key(b.id)) || savedDefaults.has(b.id)
  const configured = (b: Backend) => hasDefault(b) || Boolean(b.loginProfiles?.length)

  return {
    configured,
    visible: (backends ?? []).filter((b) => configured(b) && !isHidden(b.id)),
    chatLogins(b: Backend) {
      if (!b.available) return []
      return agentLogins(b).filter((id) => id !== null || (hasDefault(b) && b.signedIn !== false))
    },
    isHidden,
    setHidden(agent: string, hide: boolean) {
      const current = prefs.hiddenAgents.get()
      const id = key(agent)
      if (current.includes(id) !== hide) saveHidden(toggled(current, id))
    },
  }
}
