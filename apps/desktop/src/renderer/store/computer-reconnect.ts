import type { Connection } from './bot-mirror.ts'
import type { SSHState } from '../../shared/ssh.ts'
import { sshComputers } from '../../shared/ssh-startup.ts'

/** What a computer's heading reads of its store to offer Reconnect. */
export interface ReconnectSubject {
  readonly computer: { id: string }
  readonly shownConnection: Connection
  readonly isUnreachable: boolean
  restartStream(): void
}

/** Its heading's Reconnect: offered while it reads Offline (not asleep, waking or updating, which come back on their own, nor without access). */
export interface ComputerReconnect {
  /** Present while it reads Offline. */
  reconnect?: () => void
  /** An attempt is under way: the tunnel of an SSH computer, the events stream of any other. */
  connecting: boolean
}

/**
 * An SSH computer reconnects its tunnel from the start of its backoff (`ssh:connect`, on a new tunnel); any other
 * restarts its events stream at once. While the tunnel is down the computer may still show another store (its
 * account's), which restarts too. A failed attempt shows as Offline again, with the button back.
 */
export function computerReconnect(store: ReconnectSubject, ssh: SSHState, connectSSH: (profileId: string) => void): ComputerReconnect {
  const kind = store.shownConnection.kind
  const entry = sshComputers(ssh).get(store.computer.id)
  const streams = !entry?.link
  const connecting = (entry ? ssh.status[entry.profile.id]?.kind === 'connecting' : false) || (streams && kind === 'connecting')
  if (!store.isUnreachable || kind === 'unauthorized') return { connecting }
  return {
    connecting,
    reconnect: () => {
      if (entry) connectSSH(entry.profile.id)
      if (streams) store.restartStream()
    },
  }
}
