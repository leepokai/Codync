import { useEffect, useRef, useState } from 'react'
import { useStore } from '../../store/context'
import type { AgentModels } from '@shared/agent-models'
import { errorText } from './drafts'
import { trNow } from '../../lib/tr-now.ts'
import {
  agentModelsRequest,
  agentModelsScopeKey,
  normalizeLoginProfile,
  resolveAgentModelsCatalogs,
  shouldKeepSharedModels,
  type ScopedAgentModels,
} from './agent-models-query.ts'

/** What the agent behind `backend` offers, loaded from the selected computer. */
export interface AgentModelsState {
  catalog: AgentModels | null
  modeCatalog: AgentModels | null
  loading: boolean
  failure: string | null
  reload: () => void
}

/**
 * A catalog's models as a picker lists them (`options`): the agent's default first, under the id `''`, then the rest,
 * and `selection` itself where the list lacks it. `value` is the one `selection` shows as, `selected` that model, and
 * `modelOptions` its own settings.
 */
export function modelChoices(catalog: AgentModels | null, selection: string | null | undefined, tr: (text: string) => string) {
  const agentDefault = catalog?.models.find((m) => m.name.toLowerCase().startsWith('default'))
  const available = (catalog?.models ?? []).filter((m) => m.id !== agentDefault?.id)
  const current = catalog?.models.find((m) => m.id === catalog.currentModelId)
  const value = selection === agentDefault?.id ? '' : (selection ?? '')
  const selected = catalog?.models.find((m) => m.id === (value || agentDefault?.id || catalog.currentModelId))
  const modelOptions = value || catalog?.defaultModelOptions ? selected?.options ?? [] : []
  const options: { id: string; label: string }[] = [{ id: '', label: agentDefault?.name ?? (current ? tr('Default · {name}').replaceAll('{name}', () => current.name) : tr('Default')) }, ...available.map((m) => ({ id: m.id, label: m.name }))]
  if (value && !available.some((m) => m.id === value)) options.push({ id: value, label: value })
  return { value, selected, modelOptions, options }
}

/**
 * Models come from the selected computer's agent, never a bundled provider list. The list the computer gave last shows
 * at once (`store.modelsFor`, which the host's `models` events keep current); `reload` asks it to read the agent again.
 * A custom command lists no models, only Codync's modes (Ask me, Approve automatically) for its permission control.
 */
export function useAgentModels(backend: string, loginProfile?: string | null, botId?: string | null): AgentModelsState {
  const store = useStore()
  const online = store.connection.kind === 'online'
  const [loading, setLoading] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  const [retry, setRetry] = useState(0)
  const asked = useRef(0)
  const custom = backend === 'custom'
  const profile = normalizeLoginProfile(loginProfile)
  const scopeKey = agentModelsScopeKey(store.computer.id, backend, profile, botId)
  const [scoped, setScoped] = useState<ScopedAgentModels | null>(null)
  const shared = store.modelsFor(backend, profile)
  const { catalog, modeCatalog } = resolveAgentModelsCatalogs(shared, scoped, scopeKey, botId)

  useEffect(() => {
    setFailure(null)
    setLoading(false)
    setScoped((prev) => (prev && prev.key === scopeKey ? prev : null))
    if (!backend) return
    const client = store.client
    if (!online || !client) {
      if (!custom && !store.modelsFor(backend, profile)) {
        setFailure(trNow('Connect to this computer to load its models. You can still enter a model ID.'))
      }
      return
    }
    const refresh = retry !== asked.current
    asked.current = retry
    let cancelled = false
    setLoading(true)
    client
      .call<AgentModels>('agentModels', agentModelsRequest(backend, profile, refresh, botId), 300_000)
      .then((res) => {
        if (cancelled) return
        if (botId) {
          setScoped({ key: scopeKey, catalog: res })
          // A bot-specific catalog (Turbo) must not leak into the shared per-agent cache.
          if (shouldKeepSharedModels(backend, res)) store.keepModels(backend, profile, res)
        } else {
          setScoped(null)
          store.keepModels(backend, profile, res)
        }
      })
      // A host before Codync's modes for a custom command has no list for it: its picker stays as it was, no failure.
      .catch((e: unknown) => !cancelled && !custom && setFailure(`Couldn't load models: ${errorText(e)}`))
      .finally(() => !cancelled && setLoading(false))
    return () => {
      cancelled = true
    }
  }, [store, store.computer.id, store.client, backend, profile, botId, scopeKey, online, retry, custom])

  return { catalog, modeCatalog, loading, failure, reload: () => setRetry((r) => r + 1) }
}
