import type { SetupTerminalFailure } from '@shared/analytics'
import type { HostClient, HostError } from '../client/host-client'

/**
 * How long a terminal keeps reattaching (iOS and Android `ReconnectBudget`): it gives up only once its failed attempts
 * have taken `limitMs` while the computer was reachable. Time away (the computer offline, the link reconnecting) never
 * counts, any output starts it over, and one attempt counts for `perAttemptMs` at most: a stream that stayed open for
 * minutes and then dropped is one failure, not minutes of them.
 */
export class ReconnectBudget {
  private spent = 0
  private readonly limitMs: number
  private readonly perAttemptMs: number

  constructor(limitMs = 30_000, perAttemptMs = 5_000) {
    this.limitMs = limitMs
    this.perAttemptMs = perAttemptMs
  }

  reset() {
    this.spent = 0
  }

  /** One failed attempt that took `elapsedMs` (with its wait before the next); true once it is time to give up. */
  failed(elapsedMs: number, reachable: boolean): boolean {
    if (reachable) this.spent += Math.min(elapsedMs, this.perAttemptMs)
    return this.spent >= this.limitMs
  }
}

/**
 * Why a terminal didn't start: the computer refused it, its Codync is too old for it (an unknown method or step, or a
 * channel too old to name its version), or it never answered (iOS `SetupTerminalFailure.start(after:)`).
 */
export function startFailure(error: unknown): Extract<SetupTerminalFailure, 'start' | 'refused' | 'outdated_host'> {
  const e = error as Partial<Pick<HostError, 'status' | 'message' | 'versionRefusal'>> | null
  if (typeof e?.status !== 'number') return 'start'
  if (e.versionRefusal) return e.versionRefusal.version === null ? 'outdated_host' : 'refused'
  if (e.status === 404 || e.message?.startsWith('`step` is')) return 'outdated_host'
  // Status 0 is no answer at all: unreachable, offline or asleep.
  return e.status === 0 ? 'start' : 'refused'
}

/**
 * The output stream of terminal `id` on whichever client the computer has at each attempt: a link that reconnects (an
 * SSH tunnel on a new local port, a new relay channel) replaces the client, so one kept from the start would keep
 * dialing a link that is gone. With no client right now, the attempt fails at once with `unreachable` and is tried again.
 */
export function terminalStream(client: () => HostClient | null, id: string, unreachable: () => { status: number; message: string }): FollowOptions['stream'] {
  return (onLine, onEnd) => {
    const current = client()
    if (!current) {
      queueMicrotask(() => onEnd(unreachable()))
      return () => {}
    }
    return current.transport.stream(`/term/${encodeURIComponent(id)}`, onLine, onEnd)
  }
}

/** How following a terminal ended. */
export type FollowEnd =
  | { kind: 'exited'; code: number }
  | { kind: 'gone'; message: string }
  | { kind: 'gaveUp'; message: string }
  | { kind: 'cancelled' }

export interface FollowOptions {
  /** Opens its output stream (`/term/<id>`): each line one event, `onEnd` with the error that cut it, or null. */
  stream: (onLine: (line: string) => void, onEnd: (error: { status: number; message: string } | null) => void) => () => void
  /** The computer is reachable right now: only a failure while it is counts toward giving up. */
  reachable: () => boolean
  /** A new attachment starts: the host replays the whole scrollback, so what was drawn goes. */
  onAttach: () => void
  onOutput: (base64: string) => void
  onExit: (code: number) => void
  retryMs?: number
  budget?: ReconnectBudget
  now?: () => number
}

/**
 * Follows a terminal of the computer until it exits: what it printed so far, then live, reattaching after a dropped
 * connection. A stream that ends with no exit code (the link under it changed) is no failure; a 404 means the computer
 * no longer has it. `stop` cancels it.
 */
export function followTerminal({ stream, reachable, onAttach, onOutput, onExit, retryMs = 1_000, budget = new ReconnectBudget(), now = Date.now }: FollowOptions) {
  let cancelled = false
  let stopStream: (() => void) | null = null
  let wake: (() => void) | null = null
  /** Ends the attachment under way, for `stop`: a stopped stream may never call its `onEnd`. */
  let settle: ((end: FollowEnd) => void) | null = null

  const attach = () =>
    new Promise<FollowEnd | 'retry'>((resolve) => {
      settle = resolve
      const started = now()
      let exited: number | null = null
      onAttach()
      stopStream = stream(
        (line) => {
          budget.reset()
          let raw: { type: string; data?: string; code?: number }
          try {
            raw = JSON.parse(line)
          } catch {
            return
          }
          if (raw.type === 'output' && raw.data) onOutput(raw.data)
          else if (raw.type === 'exit') {
            exited = raw.code ?? -1
            onExit(exited)
          }
        },
        (error) => {
          stopStream = null
          if (exited !== null) resolve({ kind: 'exited', code: exited })
          else if (error?.status === 404) resolve({ kind: 'gone', message: error.message })
          else if (error && budget.failed(now() - started + retryMs, reachable())) resolve({ kind: 'gaveUp', message: error.message })
          else resolve('retry')
        },
      )
    })

  const run = async (): Promise<FollowEnd> => {
    while (!cancelled) {
      const end = await attach()
      if (end !== 'retry') return end
      if (cancelled) break
      await new Promise<void>((resolve) => {
        wake = resolve
        setTimeout(resolve, retryMs)
      })
      wake = null
    }
    return { kind: 'cancelled' }
  }

  return {
    done: run(),
    stop() {
      cancelled = true
      stopStream?.()
      stopStream = null
      settle?.({ kind: 'cancelled' })
      wake?.()
    },
  }
}
