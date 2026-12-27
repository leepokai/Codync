import type { Limit } from '@shared/limits'
import type { AccessLevel, AccessRow, Network, NetworkRule, NetworkView } from '@shared/network'
import { accessTable, changedRow, withRow } from '../lib/access-rules'
import type { BotStore } from './bot-store'

/**
 * A managed computer's networks (codync-network) through its host's loopback API: the calls
 * behind the Network section. Membership is decided at a computer, so only loopback works; the
 * `network` event keeps `store.network` current, and each change reads it again in case the
 * event is still on its way. `network` is a network's id.
 */

/** Joining asks the inviting computer; asking every computer waits for the ones that are away. */
const SLOW = 30_000

async function call<T>(store: BotStore, method: string, body: object = {}, timeout?: number) {
  return (await store.ready()).call<T>(method, body, timeout)
}

/** Reads the view again; the host asks the other computers in the background when it's stale. */
export async function refreshNetwork(store: BotStore) {
  try {
    store.setNetwork(await call<NetworkView>(store, 'networkView'))
  // eslint-disable-next-line no-restricted-syntax -- a host without the network screens, or one that went away: the next connection reads it again
  } catch {}
}

async function changing<T>(store: BotStore, work: () => Promise<T>): Promise<T> {
  const result = await work()
  await refreshNetwork(store)
  return result
}

/** `other`'s own copy of `net`: none when it isn't in it, or its host is too old to say. */
export const copyOf = (net: Network, other: BotStore) => other.network?.networks.find((n) => n.key !== undefined && n.key === net.key)

/** An empty field is the host's default. */
const orNull = (text: string) => text.trim() || null

/** The whole access table, in order (loopback only, like who is in the network). */
const saveAccess = (store: BotStore, rows: AccessRow[]) => changing(store, () => call(store, 'setAccessRules', { rows }))

export const network = {
  /** Asks every computer in every network now. */
  peers: (store: BotStore) => changing(store, () => call(store, 'networkPeers', {}, SLOW)),
  /** Keeps the recovery code on the store until the user says they saved it, wherever they went meanwhile. */
  create: async (store: BotStore, networkName: string, name: string, connector: string) => {
    // `name` is the one the host gave it, maybe numbered (`home-2`).
    const made = await call<{ recoveryCode: string; computer: string; name: string }>(
      store, 'networkCreate', { network: orNull(networkName), name: orNull(name), connector }, SLOW,
    )
    await refreshNetwork(store)
    store.setRecoveryCode({ code: made.recoveryCode, network: made.name, computer: made.computer })
  },
  join: (store: BotStore, invite: string, networkName: string, name: string, connector: string) =>
    changing(store, () => call(store, 'networkJoin', { invite: invite.trim(), network: orNull(networkName), name: orNull(name), connector }, SLOW)),
  leave: (store: BotStore, network: string) => changing(store, () => call(store, 'networkLeave', { network })),
  invite: (store: BotStore, network: string) => call<{ invite: string; expiresAt: number }>(store, 'networkInvite', { network }),
  /**
   * Puts `other` in `net`: an invite made here, used there with the same connector. A computer this app manages over SSH
   * joins through its tunnel; a cloud computer, which takes `network*` calls only at itself, gets the invite sealed to
   * its box key through the Codync cloud from this computer's host, and joins on its own (its `network` event follows).
   */
  add: async (store: BotStore, net: Network, other: BotStore) => {
    if (other.isLoopback) {
      const { invite } = await network.invite(store, net.id)
      await network.join(other, invite, '', '', net.connector)
    } else {
      await call(store, 'networkInviteCloud', { network: net.id, computerId: other.computer.id, boxKey: other.computer.boxKey, providerName: other.cloudHosting?.providerName }, SLOW)
    }
    await refreshNetwork(store)
  },
  promote: (store: BotStore, network: string, computer: string) => changing(store, () => call(store, 'networkPromote', { network, computer })),
  remove: (store: BotStore, network: string, computer: string, cascade: boolean) =>
    changing(store, () => call(store, 'networkRemove', { network, computer, cascade })),
  recover: (store: BotStore, network: string, code: string) => changing(store, () => call(store, 'networkRecover', { network, code: code.trim() })),
  /** A network's rules: the host replaces that network's rows of the computer's access rules. */
  setRules: (store: BotStore, net: Network, rules: NetworkRule[]) => changing(store, () => call(store, 'setNetworkRules', { network: net.id, rules })),
  /** Row `at` of access rules group `kind` at `level` (`null`: deleted), saving the whole table (loopback only). */
  setAccessRow: (store: BotStore, kind: string, at: number, level: AccessLevel | null) =>
    saveAccess(store, accessTable(changedRow(store.network?.accessRules ?? [], kind, at, level))),
  /** `row` first in access rules group `kind`, replacing one for the same sender and bot. */
  addAccessRow: (store: BotStore, kind: string, row: AccessRow) => saveAccess(store, accessTable(withRow(store.network?.accessRules ?? [], kind, row))),
  /** This computer's own row, between its threads and bots. */
  setLocalAccess: (store: BotStore, local: AccessLevel) => changing(store, () => call(store, 'setAccessRules', { local })),
  /** What a computer no rule matches gets in `net`. */
  setDefaultAccess: (store: BotStore, net: Network, defaultAccess: AccessLevel) => changing(store, () => call(store, 'setNetworkRules', { network: net.id, defaultAccess })),
  /** A cloud assistant's address is the account's: the host changes it there, for every computer. */
  renameAssistant: (store: BotStore, clientId: string, name: string) => changing(store, () => call(store, 'renameAssistant', { clientId, name })),
  forgetAssistant: (store: BotStore, clientId: string) => changing(store, () => call(store, 'forgetAssistant', { clientId })),
  /** The computer's limit on a session's wakes by push: shown at once, put back if the host refuses it. */
  setSessionWakes: async (store: BotStore, limit: Limit) => {
    const view = store.network
    if (!view) return
    store.setNetwork({ ...view, sessionWakes: limit })
    try {
      await call(store, 'setSessionWakes', limit)
    } catch (e) {
      if (store.network) store.setNetwork({ ...store.network, sessionWakes: view.sessionWakes })
      throw e
    }
  },
}
