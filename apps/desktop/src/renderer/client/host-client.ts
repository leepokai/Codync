import type { CallError, RelayAbsence, RelayPresence, StreamData, StreamStamp, VersionRefusal } from '@shared/ipc'
import { parseAgentSetups, type AgentSetup } from '@shared/agent-setups'
import {
  normalizeBot,
  normalizeScreen,
  type AccessRequest,
  type Bot,
  type CloudStatus,
  type Entry,
  type Hello,
  type PairingRequest,
  type ReplyQuote,
  type ScreenState,
  type Usage,
} from '@shared/models'
import { parseAlert, type HostAlert } from '@shared/alerts'
import type { AgentModels } from '@shared/agent-models'
import type { Artifact, ArtifactChunk, LibraryItem } from '@shared/artifacts'
import { parseCallCue, type CallCue } from '@shared/calls'
import type { NetworkView } from '@shared/network'
import { parseThreadEntry } from '@shared/threads'
import { trNow } from '../lib/tr-now.ts'
import { inBatches } from './event-batch'
import type { Reportable } from '@shared/error-report'

/** How a client reaches a host API: loopback (the computer's own host or an SSH tunnel) or the relay (a cloud computer). */
export type HostRoute = 'loopback' | 'direct' | 'relay'

export class HostError extends Error implements Reportable {
  override readonly name = 'HostError'

  constructor(
    readonly status: number,
    message: string,
    /** The computer isn't connected to the relay (`RelayPresence`): asleep (the connection wakes a cloud computer) or
     * off, or a cloud computer the relay is waking. */
    readonly presence: RelayAbsence | null = null,
    /** The computer turned the channel's handshake down for this app's version or its own (`CallError.versionRefusal`). */
    readonly versionRefusal: VersionRefusal | null = null,
    /** The host method the call was for (null for a stream or a failure before any call). */
    readonly method: string | null = null,
  ) {
    super(message)
  }

  /** What error tracking gets: the method and status, never the message (which can name files or bots). */
  get reportValue() {
    return [this.method, `status ${this.status}`].filter(Boolean).join(' · ')
  }

  static unreachable() {
    return new HostError(0, trNow("Can't reach your computer. Is it on and connected to the internet?"))
  }

  /** The link failed, not the request: the same call can work once the computer is reachable again. */
  get isTransient() {
    return this.status === 0
  }
}

export interface HostTransport {
  /** How it reaches the host, shown in the chat header. */
  readonly route?: HostRoute
  call(method: string, body: unknown, timeoutMs: number): Promise<unknown>
  /** Each element is one event's JSON (what SSE puts after `data:`), and its stamp when the main process passed it on. */
  stream(path: string, onData: StreamData, onEnd: (error: HostError | null) => void): () => void
  /** Each presence the relay tells of the computer, through the relay only. */
  onPresence?(cb: (presence: RelayPresence) => void): () => void
}

export class LoopbackTransport implements HostTransport {
  readonly route = 'loopback'

  constructor(
    readonly baseURL: string,
    private token: string,
  ) {}

  async call(method: string, body: unknown, timeoutMs: number) {
    try {
      return await window.codync.host.call(this.baseURL, this.token, method, body, timeoutMs)
    } catch (e) {
      const error = e as CallError
      const message = error.status === 401 ? trNow("This device isn't allowed on that computer anymore.") : error.message
      throw new HostError(error.status ?? 0, message, null, null, method)
    }
  }

  stream(path: string, onData: StreamData, onEnd: (error: HostError | null) => void) {
    return window.codync.host.stream(`${this.baseURL}${path}`, this.token, onData, (error) =>
      onEnd(error ? new HostError(error.status, error.message) : null),
    )
  }
}

/** An SSH computer whose tunnel is reconnecting: there's nothing to dial, so it reads as an unreachable computer. */
export class AwayTransport implements HostTransport {
  readonly route = 'loopback'

  call(): Promise<unknown> {
    return Promise.reject(HostError.unreachable())
  }

  stream(_path: string, _onData: (line: string) => void, onEnd: (error: HostError | null) => void) {
    const timer = setTimeout(() => onEnd(HostError.unreachable()))
    return () => clearTimeout(timer)
  }
}

/** An account computer through the relay's encrypted channel, which the main process keeps (`main/channel`). */
export class ChannelTransport implements HostTransport {
  readonly route = 'relay'

  constructor(
    readonly computerId: string,
    private signKey: string,
  ) {}

  async call(method: string, body: unknown, timeoutMs: number) {
    try {
      return await window.codync.channel.call(this.computerId, this.signKey, method, body, timeoutMs)
    } catch (e) {
      throw channelError(e as CallError, method)
    }
  }

  stream(path: string, onData: StreamData, onEnd: (error: HostError | null) => void) {
    return window.codync.channel.stream(this.computerId, this.signKey, path, onData, (error) => onEnd(error ? channelError(error) : null))
  }

  onPresence(cb: (presence: RelayPresence) => void) {
    return window.codync.channel.onPresence((p) => p.computerId === this.computerId && cb(p.presence))
  }
}

const channelError = (e: CallError, method: string | null = null) => new HostError(e.status ?? 0, e.message, e.presence ?? null, e.versionRefusal ?? null, method)

export type HostEvent =
  | { type: 'icons'; iconsRevision: number; icons: import('@shared/custom-icons').CustomIcons }
  /** `network` is null from hosts before the network view, `agentSetups` from hosts before background installs. `catchUp` events follow before the live ones (null from hosts before 2.32.0). `workflows` is absent on older hosts. */
  | { type: 'hello'; hostId: string; computerId?: string; rev: number; usage: Usage; screen: ScreenState | null; network: NetworkView | null; agentSetups: AgentSetup[] | null; icons?: import('@shared/custom-icons').CustomIcons; catchUp: number | null; workflows?: boolean }
  | { type: 'bot'; bot: Bot; completionPublished?: boolean }
  /** Live only: a bot is done, needs you or failed (never replayed in a catch-up). */
  | { type: 'alert'; alert: HostAlert }
  | { type: 'botDeleted'; id: string; rev: number }
  | { type: 'entry'; entry: Entry }
  /** One entry of a thread's transcript (never a chat's); the catch-up has none. */
  | { type: 'threadEntry'; thread: string; entry: Entry }
  | { type: 'usage'; usage: Usage }
  /** An agent's model list the computer just read (`loginProfile` null: the default login); no rev. */
  | { type: 'models'; backend: string; loginProfile: string | null; models: AgentModels }
  /** An artifact was published, updated or renamed (the catch-up replays it too). */
  | { type: 'artifact'; artifact: Artifact }
  | { type: 'screen'; screen: ScreenState }
  | { type: 'accessRequests'; requests: AccessRequest[] }
  | { type: 'pairingRequests'; requests: PairingRequest[] }
  | { type: 'cloud'; cloud: CloudStatus }
  /** The computer took a new name (a cloud computer renamed from any device): its `hello` says it from now on. */
  | { type: 'name'; name: string }
  /** The computer's automatic bot order was switched (from any device): its `hello` says it from now on. */
  | { type: 'autoOrder'; enabled: boolean }
  /** *Show bot threads' status* was switched (from any device): its `hello` says it from now on. */
  | { type: 'botThreadStatus'; enabled: boolean }
  /** *Resend when the limit resets* was switched (from any device): its `hello` says it from now on. */
  | { type: 'autoResend'; enabled: boolean }
  /** The computer's choice of when old threads are deleted changed (from any device): its `hello` says it from now on. */
  | { type: 'threadKeepDays'; days: number }
  /** This computer's network changed (members, roles, presence, offered bots) or cloud assistants were switched. */
  | { type: 'network'; network: NetworkView }
  /** What one of a bot's other computers lets it do changed (`botComputers` answers anew); no rev. */
  | { type: 'botComputers'; botId: string }
  /** Where the computer's installs stand, after any of them changed (started, asked something, ended). */
  | { type: 'agentSetups'; setups: AgentSetup[] }
  /** For the voice of a call in this app (only the computer's own apps receive this computer's calls' cues). */
  | { type: 'call'; cue: CallCue }
  | { type: 'resync' }
  /** One this app has no use for. */
  | { type: 'skipped' }
  /** A workflow change. It carries no `rev` and never means the event stream is unreadable. */
  | { type: 'workflow'; change: 'graph' | 'enabled' | 'run' | 'step' | 'deleted'; workflowId: string; runId: string | null; stepId?: string; enabled?: boolean }
  /** An event this app version couldn't read (host newer/older than the app). */
  | { type: 'undecodable'; kind: string }

export function parseEvent(line: string): HostEvent | null {
  let raw: Record<string, unknown>
  try {
    raw = JSON.parse(line) as Record<string, unknown>
  } catch {
    return null
  }
  const type = raw.type
  switch (type) {
    case 'icons':
      return { type, iconsRevision: Number(raw.iconsRevision ?? 0), icons: (raw.icons ?? {}) as import('@shared/custom-icons').CustomIcons }
    case 'hello':
      return {
        type,
        hostId: (raw.hostId as string) ?? '',
        ...(typeof raw.computerId === 'string' && raw.computerId ? { computerId: raw.computerId } : {}),
        rev: (raw.rev as number) ?? 0,
        usage: (raw.usage as Usage) ?? { providers: [] },
        screen: normalizeScreen(raw.screen as ScreenState | undefined),
        network: (raw.network as NetworkView | undefined) ?? null,
        agentSetups: raw.agentSetups === undefined ? null : parseAgentSetups(raw.agentSetups),
        workflows: raw.workflows === true,
        icons: raw.icons as import('@shared/custom-icons').CustomIcons | undefined,
        catchUp: typeof raw.catchUp === 'number' ? raw.catchUp : null,
      }
    case 'bot': {
      const bot = raw.bot as (Bot & { deleted?: boolean }) | undefined
      if (!bot || typeof bot.id !== 'string') return { type: 'undecodable', kind: 'bot' }
      if (bot.deleted) return { type: 'botDeleted', id: bot.id, rev: bot.rev ?? 0 }
      return { type, bot: normalizeBot(bot), completionPublished: typeof raw.completionPublished === 'boolean' ? raw.completionPublished : undefined }
    }
    case 'entry': {
      const entry = raw.entry as Entry | undefined
      if (!entry || typeof entry.id !== 'string' || typeof entry.botId !== 'string') return { type: 'undecodable', kind: 'entry' }
      return { type, entry: { ...entry, data: entry.data ?? {} } }
    }
    case 'threadEntry': {
      const parsed = parseThreadEntry(raw)
      return parsed ? { type, ...parsed } : null
    }
    case 'usage':
      return raw.usage ? { type, usage: raw.usage as Usage } : null
    case 'models': {
      const models = raw.models as AgentModels | undefined
      if (typeof raw.backend !== 'string' || !Array.isArray(models?.models)) return null
      return { type, backend: raw.backend, loginProfile: typeof raw.loginProfile === 'string' ? raw.loginProfile : null, models }
    }
    case 'artifact': {
      const artifact = raw.artifact as Artifact | undefined
      return artifact && typeof artifact.id === 'string' && typeof artifact.botId === 'string' ? { type, artifact } : null
    }
    case 'screen': {
      const screen = normalizeScreen(raw.screen as ScreenState | undefined)
      return screen ? { type, screen } : null
    }
    case 'accessRequests':
      return { type, requests: (raw.requests as AccessRequest[]) ?? [] }
    case 'pairingRequests':
      return { type, requests: (raw.requests as PairingRequest[]) ?? [] }
    case 'cloud':
      return raw.cloud ? { type, cloud: raw.cloud as CloudStatus } : null
    case 'name':
      return typeof raw.name === 'string' ? { type, name: raw.name } : null
    case 'autoOrder':
    case 'botThreadStatus':
    case 'autoResend':
      return typeof raw.enabled === 'boolean' ? { type, enabled: raw.enabled } : null
    case 'threadKeepDays':
      return typeof raw.days === 'number' ? { type, days: raw.days } : null
    case 'network':
      return raw.network ? { type, network: raw.network as NetworkView } : null
    case 'botComputers':
      return typeof raw.botId === 'string' ? { type, botId: raw.botId } : null
    case 'agentSetups':
      return { type, setups: parseAgentSetups(raw.setups) }
    case 'call': {
      const cue = parseCallCue(raw)
      return cue ? { type, cue } : null
    }
    case 'alert': {
      const alert = parseAlert(raw.alert)
      return alert ? { type, alert } : null
    }
    case 'resync':
      return { type }
    case 'workflow': {
      const change = raw.change
      const workflowId = raw.workflowId
      if (typeof workflowId !== 'string') return null
      if (change !== 'graph' && change !== 'enabled' && change !== 'run' && change !== 'step' && change !== 'deleted') return null
      return {
        type,
        change,
        workflowId,
        runId: typeof raw.runId === 'string' ? raw.runId : null,
        stepId: typeof raw.stepId === 'string' ? raw.stepId : undefined,
        enabled: typeof raw.enabled === 'boolean' ? raw.enabled : undefined,
      }
    }
    default:
      return null
  }
}

export interface ThreadUploadTarget {
  taskId: string
  expectedThreadId: string
  guarded?: boolean
}

/** Typed host calls (host/src/api/); anything else goes through `call`. */
export class HostClient {
  readFile(entryId: string, fileId: string, offset: number): Promise<{ data: string; size: number }> {
    return this.call('readFile', { entryId, fileId, offset })
  }

  library(botId: string): Promise<{ items: LibraryItem[] }> {
    return this.call('library', { botId })
  }

  readArtifact(botId: string, artifactId: string, offset: number): Promise<ArtifactChunk> {
    return this.call('readArtifact', { botId, artifactId, offset })
  }

  renameArtifact(botId: string, artifactId: string, title: string): Promise<{ artifact: Artifact }> {
    return this.call('renameArtifact', { botId, artifactId, title })
  }

  constructor(readonly transport: HostTransport) {}

  call<T>(method: string, body: unknown = {}, timeoutMs = 20_000): Promise<T> {
    return this.transport.call(method, body, timeoutMs) as Promise<T>
  }

  /** Catch-up since `since`, then live updates; `stamp`, when the main process passed the event on (now, without one). */
  events(since: number, client: string, onEvent: (e: HostEvent, stamp: StreamStamp) => void, onEnd: (error: HostError | null) => void) {
    const query = new URLSearchParams({ since: String(since), client })
    const batch = inBatches(({ line, stamp }: { line: string; stamp: StreamStamp }) => {
      // One this app has no use for still counts toward the catch-up `hello` announced.
      onEvent(parseEvent(line) ?? { type: 'skipped' }, stamp)
    })
    const close = this.transport.stream(`/events?${query}`, (line, stamp = { sentAt: Date.now(), awakeSince: 0 }) => batch.push({ line, stamp }), (error) => {
      try {
        batch.flush()
      } finally {
        batch.close()
        onEnd(error)
      }
    })
    return () => {
      batch.close()
      close()
    }
  }

  hello() {
    return this.call<Hello>('hello').then((h) => {
      return { ...h, backends: h.backends ?? [], screen: normalizeScreen(h.screen) ?? undefined, workflows: h.workflows === true }
    })
  }

  async history(botId: string, beforeSeq: number, limit = 100) {
    return (await this.call<{ entries: Entry[] }>('history', { botId, beforeSeq, limit })).entries
  }

  /** `pasted`: what the user pasted rather than typed, which memory never takes as their own words. `replyTo`: the
   * chat message this one replies to, or the part of it the user selected (`replyPart`). */
  /** `call`: the voice call it was said in (on-device or speech to text). */
  async send(botId: string, text: string, clientNonce: string, attachments: string[] | null, pasted: string[] = [], replyTo: ReplyQuote | null = null, call: string | null = null) {
    const reply = replyTo ? { replyTo: replyTo.id, ...(replyTo.part ? { replyPart: replyTo.text } : {}) } : {}
    return (await this.call<{ entry: Entry }>('send', { botId, text, clientNonce, attachments, ...(pasted.length ? { pasted } : {}), ...reply, ...(call ? { call } : {}) })).entry
  }

  /** Bytes per `upload` call: base64 of it stays well under the channel's 1 MiB message. */
  static uploadChunk = 384 * 1024

  /** One file for a message, in chunks: to `botId`'s chat, or with `taskId` to the thread of that task of the bot's;
   *  with no `botId` (''), for a thread starting without a bot. */
  async upload(botId: string, uploadId: string, name: string, data: Uint8Array, thread?: ThreadUploadTarget, checkActive?: () => void) {
    const { guarded, ...target } = thread ?? {}
    const method = guarded ? 'uploadToExpectedThread' : 'upload'
    let offset = 0
    do {
      checkActive?.()
      const end = Math.min(offset + HostClient.uploadChunk, data.length)
      await this.call(method, { ...(botId ? { botId } : {}), ...target, uploadId, name, data: toBase64(data.subarray(offset, end)), offset, done: end === data.length }, 60_000)
      offset = end
    } while (offset < data.length)
  }

  async readUpload(botId: string, uploadId: string, checkActive?: () => void) {
    const parts: Uint8Array[] = []
    let size = 0
    for (;;) {
      checkActive?.()
      const res = await this.call<{ data: string; size: number }>('readUpload', { botId, uploadId, offset: size }, 60_000)
      checkActive?.()
      const chunk = fromBase64(res.data)
      if (!chunk.length) break
      parts.push(chunk)
      size += chunk.length
      if (size >= res.size) break
    }
    const out = new Uint8Array(size)
    let at = 0
    for (const p of parts) {
      out.set(p, at)
      at += p.length
    }
    return out
  }
}

export function toBase64(bytes: Uint8Array) {
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(binary)
}

export function fromBase64(text: string) {
  const binary = atob(text)
  const out = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i)
  return out
}
