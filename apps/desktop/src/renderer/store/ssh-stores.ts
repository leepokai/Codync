import type { Computer } from '@shared/models'
import type { SSHAttachment, SSHProfile } from '@shared/ssh'

/** What the reconciler needs of a computer's store (`BotStore`). */
export interface SSHStore {
  updateComputer(change: (c: Computer) => Computer): void
  restartStream(): void
}

/** What the reconciler needs of the window's model (`AppModel`). */
export interface SSHStoreHost<S> {
  computers: Computer[]
  store(id: string): S | null
  attach(computer: Computer, store: S): void
  detach(id: string): void
}

/** computer id → its store and the tunnel the store goes through (null while that reconnects) */
export type HeldSSHStores<S> = Map<string, { store: S; link: SSHAttachment | null }>

const sameLink = (a: SSHAttachment | null, b: SSHAttachment | null) => a?.baseURL === b?.baseURL && a?.token === b?.token

/**
 * Brings the window's stores in line with the SSH computers it lists (`sshComputers`): a store held through a
 * reconnect only restarts its stream on the new tunnel; a computer another store has (its own host, the account's)
 * while the tunnel is down stays with that store; a computer no longer listed is detached, if the store is still ours.
 * `make` builds a store whose connections go through the tunnel `ours` holds then.
 */
export function syncSSHStores<S extends SSHStore>(
  shown: Map<string, { profile: SSHProfile; link: SSHAttachment | null }>,
  ours: HeldSSHStores<S>,
  app: SSHStoreHost<S>,
  make: (computer: Computer) => S,
) {
  const attach = (id: string, profile: SSHProfile, link: SSHAttachment | null) => {
    const cached = app.computers.find((c) => c.id === id)
    const computer: Computer = {
      id, name: link?.computer.name ?? cached?.name ?? (profile.name || profile.host), signKey: link?.computer.signKey ?? '',
      boxKey: link?.computer.boxKey ?? null, urls: [], color: cached?.color ?? null, device: cached?.device ?? null,
    }
    const store = make(computer)
    ours.set(id, { store, link })
    app.attach(computer, store)
  }
  for (const [id, { profile, link }] of shown) {
    const held = ours.get(id)
    if (held && app.store(id) === held.store) {
      if (sameLink(held.link, link)) continue
      held.link = link
      if (link) held.store.updateComputer((c) => ({ ...c, ...link.computer }))
      held.store.restartStream()
    } else {
      ours.delete(id)
      if (link || !app.store(id)) attach(id, profile, link)
    }
  }
  for (const [id, { store }] of ours) {
    if (shown.has(id)) continue
    ours.delete(id)
    if (app.store(id) === store) app.detach(id)
  }
}
