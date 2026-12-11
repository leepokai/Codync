// Pinned agents stay on this device, like pinned workflows: pinnedAgents.{computerId}, newest last, capped.
// The key matches the phones'.

import { pref, type Pref } from '../../lib/prefs'

const MAX_PINS = 20
const cache = new Map<string, Pref<string[]>>()

export function agentPins(computerId: string) {
  let stored = cache.get(computerId)
  if (!stored) {
    stored = pref<string[]>(`pinnedAgents.${computerId}`, [])
    cache.set(computerId, stored)
  }
  return stored
}

export function pinAgent(computerId: string, id: string, pinned: boolean) {
  const stored = agentPins(computerId)
  const without = stored.get().filter((item) => item !== id)
  stored.set(pinned ? [...without, id].slice(-MAX_PINS) : without)
}
