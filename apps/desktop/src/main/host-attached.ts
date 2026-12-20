/** What `hostAttached` reads of `HostController`: its host once it answered, and `change` when that may have happened. */
export interface Attachable {
  readonly local: object | null
  on(event: 'change', listener: () => void): unknown
  off(event: 'change', listener: () => void): unknown
}

const waits = new WeakMap<Attachable, Promise<void>>()

/** Resolves once this computer's host has answered; right away when it already has. All callers share one listener. */
export function hostAttached(host: Attachable): Promise<void> {
  if (host.local) return Promise.resolve()
  let wait = waits.get(host)
  if (!wait) {
    wait = new Promise((resolve) => {
      const check = () => {
        if (!host.local) return
        host.off('change', check)
        waits.delete(host)
        resolve()
      }
      host.on('change', check)
    })
    waits.set(host, wait)
  }
  return wait
}
