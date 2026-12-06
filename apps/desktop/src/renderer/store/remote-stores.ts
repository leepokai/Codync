import type { Computer } from '@shared/models'
import type { RemoteComputerInfo } from '@shared/ipc'

/** What the reconciler needs of a computer's store: only its identity (`BotStore` here). */
export type RemoteStore = object

/** What the reconciler needs of the window's model (`AppModel`). */
export interface RemoteStoreHost<S> {
  computers: Computer[]
  store(id: string): S | null
  attach(computer: Computer, store: S): void
  detach(id: string): void
}

/** computer id → the store this hook attached, and the sign key it attached with */
export type HeldRemoteStores<S> = Map<string, { store: S; signKey: string }>

const toComputer = (info: RemoteComputerInfo, cached: Computer | undefined): Computer => ({
  id: info.id,
  name: info.name,
  signKey: info.signKey,
  boxKey: info.boxKey,
  urls: info.urls,
  cloud: info.cloud,
  device: info.device ?? cached?.device ?? null,
  color: cached?.color ?? null,
})

/**
 * Brings the window's stores in line with the computers paired from a link (`syncSSHStores`' shape): a computer
 * already attached under the same sign key stays; one whose key changed, or whose store another owner took over, is
 * attached again; one no longer listed is detached — but only while its store is still this hook's, because SSH may
 * hold that computer now, and removing it by id alone would take a working tunnel away with the forgotten link.
 */
export function syncRemoteStores<S extends RemoteStore>(
  list: RemoteComputerInfo[],
  held: HeldRemoteStores<S>,
  app: RemoteStoreHost<S>,
  make: (computer: Computer) => S,
) {
  const live = new Map(list.map((c) => [c.id, c]))
  for (const [id, info] of live) {
    const current = held.get(id)
    if (current && app.store(id) === current.store && current.signKey === info.signKey) continue
    const computer = toComputer(info, app.computers.find((c) => c.id === id))
    const store = make(computer)
    held.set(id, { store, signKey: info.signKey })
    app.attach(computer, store)
  }
  for (const id of [...held.keys()]) {
    if (live.has(id)) continue
    const current = held.get(id)!
    held.delete(id)
    if (app.store(id) === current.store) app.detach(id)
  }
}
