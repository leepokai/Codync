import { useEffect } from 'react'
import type { Computer } from '@shared/models'
import type { RemoteComputerInfo } from '@shared/ipc'
import { HostError, type HostTransport } from '../client/host-client'
import type { AppModel } from './app-model'
import { BotStore } from './bot-store'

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
      const error = e as { status?: number; message?: string }
      throw new HostError(error.status ?? 0, error.message ?? "Can't reach your computer.")
    }
  }

  stream(path: string, onData: (line: string) => void, onEnd: (error: HostError | null) => void) {
    return window.codync.remote.stream(this.computerId, path, onData, (error) =>
      onEnd(error ? new HostError(error.status, error.message) : null),
    )
  }
}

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
 * Attaches every computer paired from a link, as SSH computers are attached: one `BotStore` each, kept in step with
 * the saved list (pairing in Settings or from a URL adds one, removing it detaches it).
 */
export function useRemoteAttachments(app: AppModel) {
  useEffect(() => {
    // computer id → the sign key it was attached with
    const attached = new Map<string, string>()
    const sync = (list: RemoteComputerInfo[]) => {
      const live = new Map(list.map((c) => [c.id, c]))
      for (const [id, info] of live) {
        if (attached.get(id) === info.signKey) continue
        const computer = toComputer(info, app.computers.find((c) => c.id === id))
        app.attach(computer, new BotStore(computer, false, () => new RemoteTransport(id)))
        attached.set(id, info.signKey)
      }
      for (const id of [...attached.keys()]) {
        if (live.has(id)) continue
        attached.delete(id)
        app.detach(id)
      }
    }
    void window.codync.remote.list().then(sync, () => sync([]))
    const off = window.codync.remote.onChange(sync)
    return () => {
      off()
      for (const id of attached.keys()) app.detach(id)
    }
  }, [app])
}
