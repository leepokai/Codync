import type { HostClient } from '../client/host-client'
import { errorText } from '../lib/error-text.ts'
import { Observable } from '../lib/observable.ts'
import { parseBotComputers, type BotComputers, type ComputerChange } from '../lib/bot-computers.ts'

/** Listing asks every computer now (10 s each at most, then their jobs). */
const LIST_MS = 30_000
/** A change asks that computer (15 s at most), then lists them all again. */
const CHANGE_MS = 45_000

type WithLink = <T>(op: (c: HostClient) => Promise<T>) => Promise<T>

/** A host from before remote computers answers 404 for their methods: the section isn't shown. */
const unknownMethod = (error: unknown) => typeof error === 'object' && error !== null && 'status' in error && error.status === 404

/** Who wants to hear that a bot's computers changed (the `botComputers` event, which carries no rev). */
export class ComputerWatch {
  private readonly listeners = new Map<string, Set<() => void>>()

  watch(botId: string, listener: () => void): () => void {
    const set = this.listeners.get(botId) ?? new Set()
    set.add(listener)
    this.listeners.set(botId, set)
    return () => {
      set.delete(listener)
      if (!set.size) this.listeners.delete(botId)
    }
  }

  tell(botId: string) {
    for (const listener of [...(this.listeners.get(botId) ?? [])]) listener()
  }

  /** The link came back (`hello`): a change while it was down sent no event, so every open page reads again. */
  tellAll() {
    for (const botId of [...this.listeners.keys()]) this.tell(botId)
  }
}

/** The host calls behind the Other computers section and a new thread's remote folders. */
export class RemoteComputerCalls {
  private readonly withLink: WithLink
  constructor(withLink: WithLink) {
    this.withLink = withLink
  }

  async list(botId: string): Promise<BotComputers> {
    return parseBotComputers(await this.withLink((c) => c.call('botComputers', { botId }, LIST_MS)))
  }

  async set(botId: string, change: ComputerChange): Promise<BotComputers> {
    return parseBotComputers(await this.withLink((c) => c.call('setBotComputer', { botId, ...change }, CHANGE_MS)))
  }

  stop(botId: string, computer: string, id: string) {
    return this.withLink((c) => c.call('stopRemoteWork', { botId, computer, id }, CHANGE_MS))
  }

  /** The folders in `path` there (none: the folders the bot was granted), and where that is. */
  async browse(botId: string, computer: string, path: string | null): Promise<string[]> {
    const answer = await this.withLink((c) => c.call<{ folders?: unknown }>('remoteBrowse', { botId, computer, path }, LIST_MS))
    return Array.isArray(answer.folders) ? answer.folders.filter((f): f is string => typeof f === 'string') : []
  }
}

export type ComputersPhase = 'loading' | 'shown' | 'unsupported' | 'failed'

/** One bot's other computers while a view shows them: read on open and on each `botComputers` event, changed here. */
export class BotComputersModel extends Observable {
  phase: ComputersPhase = 'loading'
  view: BotComputers | null = null
  /** Why the list couldn't be read. */
  error: string | null = null
  /** Computers with a change or a stop on its way. */
  readonly busy = new Set<string>()
  /** What a computer's last change ran into, in the host's words, until the next one. */
  readonly refused = new Map<string, string>()
  private epoch = 0
  private readonly calls: RemoteComputerCalls
  readonly botId: string

  constructor(calls: RemoteComputerCalls, botId: string) {
    super()
    this.calls = calls
    this.botId = botId
  }

  /** Reads the rows again; the last answer stays shown meanwhile. */
  async load() {
    const epoch = ++this.epoch
    try {
      const view = await this.calls.list(this.botId)
      if (epoch !== this.epoch) return
      this.show(view)
    } catch (error) {
      if (epoch !== this.epoch) return
      if (unknownMethod(error)) this.phase = 'unsupported'
      else if (!this.view) this.phase = 'failed'
      this.error = errorText(error)
      this.changed()
    }
  }

  change(change: ComputerChange) {
    return this.run(change.computer, async () => this.show(await this.calls.set(this.botId, change)))
  }

  stop(computer: string, job: string) {
    return this.run(computer, async () => {
      await this.calls.stop(this.botId, computer, job)
      await this.load()
    })
  }

  browse(computer: string, path: string | null) {
    return this.calls.browse(this.botId, computer, path)
  }

  private show(view: BotComputers) {
    // A list asked for before this answer would put back what it replaced.
    this.epoch++
    this.view = view
    this.phase = 'shown'
    this.error = null
    this.changed()
  }

  private async run(computer: string, work: () => Promise<void>) {
    this.busy.add(computer)
    this.refused.delete(computer)
    this.changed()
    try {
      await work()
    } catch (error) {
      this.refused.set(computer, errorText(error))
    } finally {
      this.busy.delete(computer)
      this.changed()
    }
  }
}
