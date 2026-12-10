import { useCallback, useEffect, useRef, useState } from 'react'
import type { AgentMcp } from '../../store/bot-store'
import { useStore } from '../../store/context'

/**
 * One login's MCP servers of an agent: the last answer at once (the store's cache), then the host's, which replaces it.
 * Another login or a newer ask makes an older answer be ignored.
 */
export function useAgentMcp(backendId: string, loginProfile: string, enabled: boolean) {
  const store = useStore()
  const online = enabled && store.connection.kind === 'online'
  const [mcp, setMcp] = useState<AgentMcp | null>(null)
  const [loading, setLoading] = useState(false)
  const [failed, setFailed] = useState(false)
  const latest = useRef(0)

  const load = useCallback((refresh: boolean) => {
    const ask = ++latest.current
    setLoading(true)
    setFailed(false)
    store.agentMcp(backendId, loginProfile, refresh).then((value) => {
      if (ask === latest.current) setMcp(value)
    }).catch(() => {
      if (ask === latest.current) setFailed(true)
    }).finally(() => {
      if (ask === latest.current) setLoading(false)
    })
  }, [store, backendId, loginProfile])

  useEffect(() => {
    // The picked login's own answer, offline too: never another login's servers or failure.
    setMcp(store.cachedMcp(backendId, loginProfile) ?? null)
    setFailed(false)
    if (!online) {
      setLoading(false)
      return
    }
    load(false)
    return () => {
      latest.current++
      setLoading(false)
    }
  }, [store, backendId, loginProfile, online, load])

  return { mcp, loading, failed, refresh: () => load(true) }
}
