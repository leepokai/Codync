import { useEffect, useMemo } from 'react'
import { useModel } from '../lib/observable'
import { BotComputersModel } from './bot-computers'
import type { BotStore } from './bot-store'

/** `botId`'s other computers while the calling view shows: read now, and again when the host says one changed. None
 * without a bot. */
export function useBotComputers(store: BotStore, botId: string | null): BotComputersModel | null {
  const model = useMemo(() => (botId ? new BotComputersModel(store.remoteComputers, botId) : null), [store, botId])
  useModel(model)
  useEffect(() => {
    if (!model) return
    void model.load()
    return store.computerWatch.watch(model.botId, () => void model.load())
  }, [store, model])
  return model
}
