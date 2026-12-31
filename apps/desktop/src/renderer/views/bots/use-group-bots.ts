import { useEffect, useState } from 'react'
import type { GroupCandidate } from '@shared/groups-across'
import type { BotStore } from '../../store/bot-store'

/** The bots of the user's other computers that a group of `store`'s can take in, asked for as its form opens. None on a
 * computer that takes none, or while it doesn't say. */
export function useGroupBots(store: BotStore): GroupCandidate[] {
  const [bots, setBots] = useState<GroupCandidate[]>([])
  const offered = store.hello?.groupsAcross === true
  const client = store.client
  useEffect(() => {
    if (!offered || !client) return
    let current = true
    client.groupBots().then((all) => current && setBots(all)).catch((error: unknown) => console.warn('groupBots failed', error))
    return () => { current = false }
  }, [offered, client])
  return bots
}
