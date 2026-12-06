import { useEffect } from 'react'
import type { Computer } from '@shared/models'
import type { RelayAbsence, RemoteComputerInfo, VersionRefusal } from '@shared/ipc'
import { HostError, type HostTransport } from '../client/host-client'
import type { AppModel } from './app-model'
import { BotStore } from './bot-store'
import { syncRemoteStores, type HeldRemoteStores } from './remote-stores'

/**
 * A computer paired from a `codync://pair` link, reached on its own address by the main process's direct channel
 * (`main/remote-computers.ts`): the same calls and streams as the loopback host, no account or SSH in the way.
 */
export class RemoteTransport implements HostTransport {
  readonly route = 'direct'

  constructor(private computerId: string) {}

  async call(method: string, body: unknown, timeoutMs: number) {
    try {
      return await window.codync.remote.call(this.computerId, method, body, timeoutMs)
    } catch (e) {
      throw remoteError(e)
    }
  }

  stream(path: string, onData: (line: string) => void, onEnd: (error: HostError | null) => void) {
    return window.codync.remote.stream(this.computerId, path, onData, (error) => onEnd(error ? remoteError(error) : null))
  }
}

/** Keeps everything the main process said about a failed call, `versionRefusal` included: BotSync names which side
 *  must update from it, and a plain offline error would repeat instead. */
function remoteError(e: unknown): HostError {
  const error = e as { status?: number; message?: string; presence?: RelayAbsence; versionRefusal?: VersionRefusal }
  return new HostError(error.status ?? 0, error.message ?? "Can't reach your computer.", error.presence ?? null, error.versionRefusal ?? null)
}


/**
 * Attaches every computer paired from a link, as SSH computers are attached: one `BotStore` each, kept in step with
 * the saved list (pairing in Settings or from a URL adds one, removing it detaches it).
 */
export function useRemoteAttachments(app: AppModel) {
  useEffect(() => {
    const held: HeldRemoteStores<BotStore> = new Map()
    const make = (computer: Computer) => new BotStore(computer, false, () => new RemoteTransport(computer.id))
    const sync = (list: RemoteComputerInfo[]) => syncRemoteStores(list, held, app, make)
    void window.codync.remote.list().then(sync, () => sync([]))
    // Pairing and forgetting come through `remote:change` only, so the saved list Settings shows is kept here too.
    const off = window.codync.remote.onChange((list) => {
      app.setRemoteComputers(list)
      sync(list)
    })
    return () => {
      off()
      for (const [id, { store }] of held) if (app.store(id) === store) app.detach(id)
      held.clear()
    }
  }, [app])
}
