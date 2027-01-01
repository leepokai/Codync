import { useEffect } from 'react'
import type { GroupCandidate } from '@shared/groups-across'
import type { BotStore } from '../../store/bot-store'

/** The bots of the user's other computers that a group of `store`'s can take in: what it said last, and asked again as the
 * page opens. */
export function useGroupBots(store: BotStore): GroupCandidate[] {
  const offered = store.hello?.groupsAcross === true
  useEffect(() => store.askGroupBots(), [store, store.client, offered])
  return offered ? store.groupBots : []
}
