import type { CallError, RelayAbsence, RelayPresence, VersionRefusal } from '../../shared/ipc'
import { deviceHello, FrameCodec, unb64url, type DeviceKey } from './crypto.ts'

// One end-to-end encrypted channel to an account computer over the Codync relay (docs/reference/remote-relay.md
// §6–§7), as the iPhone's `ChannelTransport` does it, relay only: the computers the desktop app reaches this way
// are cloud computers, which have no address to dial. Open only while something uses it and someone looks at the
// window (`setAttended`), so a cloud computer can sleep once this app stops looking: a phone connects only in the
// foreground the same way.

/** A call or stream that failed, as the renderer gets it. */
export type ChannelError = CallError

/** What the channel needs from a WebSocket (the global one in the app, a fake in tests). */
export interface Socket {
  /** `WebSocket.OPEN` once it opened: sending before that throws (InvalidStateError). */
  readonly readyState: number
  send(text: string): void
  close(code?: number): void
  addEventListener(type: 'open' | 'message' | 'close' | 'error', listener: (event: { data?: unknown; code?: number }) => void): void
}

export interface ChannelSetup {
  computerId: string
  /** The computer's Ed25519 key (b64url), which must sign the handshake. */
  signKey: string
  device: DeviceKey
  /** Opens `GET {cloud}/v1/relay/device/{computerId}?v=1`, signed with the device key. */
  dial: () => Socket
  /** Called once it turned this device away for good, so the next use starts over. */
  onRefused: () => void
  /** Each presence the relay sends: whether the computer is connected, or on its way. */
  onPresence: (presence: RelayPresence) => void
}

type Inner = { id: number; ok?: unknown; err?: { status?: number; message?: string }; ev?: unknown; end?: boolean }

interface Call {
  method: string
  body: unknown
  id: number | null
  resolve: (value: unknown) => void
  reject: (error: ChannelError) => void
  timer: ReturnType<typeof setTimeout>
}

interface Sub {
  sub: 'events' | 'term'
  body: unknown
  id: number | null
  onEvent: (event: unknown) => void
  onEnd: (error: ChannelError | null) => void
}

const PING = '{"t":"ping"}'
const HEARTBEAT = 15_000
/** Nothing heard for this long (the relay answers every ping): the socket is dead. */
const SILENCE = 35_000
const HANDSHAKE = 10_000
/** Nothing has used it for this long: let go of it. */
const IDLE = 15_000
/** Keep a healthy socket through a short switch away; cloud computers stay awake only past this. */
const UNATTENDED_GRACE = 90_000
/** How this end closes a socket it gave up on. A WebSocket client may send only 1000 or 3000–4999 (1011 throws). */
const BROKEN = 4000

export const unreachable = (): ChannelError => ({ status: 0, message: "Can't reach your computer. Is it on and connected to the internet?" })
const asleep = (presence: RelayAbsence): ChannelError => ({
  status: 0,
  message: presence === 'waking' ? 'Still waking the computer: try again in a moment.' : 'Your computer is offline.',
  presence,
})

/**
 * `reject unsupportedVersion`'s `version` and `minApp` (§6.1): a host from 2.58.1 sends both, one before it neither, and
 * no fallback follows (§6.2): the refusal only picks which update the app asks for. Unsigned, like every `reject`.
 */
function versionRefusal(wire: Record<string, unknown>): VersionRefusal {
  const text = (value: unknown) => (typeof value === 'string' && value ? value : null)
  return { version: text(wire.version), minApp: text(wire.minApp) }
}

/** A handshake the computer turned down for a version. */
const versionRefused = (versionRefusal: VersionRefusal): ChannelError => ({ status: 426, message: 'Update Codync to keep using this computer.', versionRefusal })

export class RelayChannel {
  /** `offline`, `waking`: the relay says the computer isn't connected (`RelayPresence`). */
  state: 'idle' | 'connecting' | 'offline' | 'waking' | 'ready' | 'refused' = 'idle'
  private socket: Socket | null = null
  private codec: FrameCodec | null = null
  private hello: ReturnType<typeof deviceHello> | null = null
  private nextId = 0
  private calls = new Set<Call>()
  private subs = new Set<Sub>()
  private refusal: ChannelError | null = null
  private attended = false
  private closingForGrace = false
  private graceExpired = false
  private heard = 0
  private backoff = 0
  private retry: ReturnType<typeof setTimeout> | null = null
  private idle: ReturnType<typeof setTimeout> | null = null
  private unattended: ReturnType<typeof setTimeout> | null = null
  private heartbeat: ReturnType<typeof setInterval> | null = null
  private handshakeTimer: ReturnType<typeof setTimeout> | null = null
  private readonly setup: ChannelSetup

  constructor(setup: ChannelSetup) {
    this.setup = setup
  }

  get signKey() {
    return this.setup.signKey
  }

  /** An inner request (§6.5). Waits for the channel up to `timeoutMs`, a sleeping computer's wake included. */
  call(method: string, body: unknown, timeoutMs: number): Promise<unknown> {
    if (this.refusal) return Promise.reject(this.refusal)
    return new Promise((resolve, reject) => {
      const call: Call = {
        method,
        body,
        id: null,
        resolve,
        reject,
        timer: setTimeout(() => {
          if (!this.calls.delete(call)) return
          if (call.id !== null) this.sendInner({ id: call.id, cancel: true })
          reject(this.lost())
          this.settle()
        }, timeoutMs),
      }
      this.calls.add(call)
      this.use()
      if (this.codec) this.sendCall(call)
    })
  }

  /** An `events` or `term` subscription; the returned function stops it. It ends when the channel drops. */
  subscribe(sub: Sub['sub'], body: unknown, onEvent: (event: unknown) => void, onEnd: (error: ChannelError | null) => void): () => void {
    const s: Sub = { sub, body, id: null, onEvent, onEnd }
    if (this.refusal) {
      onEnd(this.refusal)
      return () => {}
    }
    this.subs.add(s)
    this.use()
    if (this.codec) this.sendSub(s)
    return () => {
      if (!this.subs.delete(s)) return
      if (s.id !== null) this.sendInner({ id: s.id, cancel: true })
      this.settle()
    }
  }

  /**
   * Nobody looks at the window: a healthy socket stays through `UNATTENDED_GRACE`, so a quick switch away never
   * cuts a channel. Looking again cancels the pending close. After the grace, the socket goes and whatever views
   * still ask for (a list they refresh) waits until someone does, up to each call's timeout.
   */
  setAttended(on: boolean, immediate = false) {
    if (on === this.attended && (on || !immediate)) return
    this.attended = on
    if (on) {
      if (this.unattended) clearTimeout(this.unattended)
      this.unattended = null
      this.closingForGrace = false
      this.graceExpired = false
      if (this.socket && !this.heartbeat) {
        this.heard = Date.now()
        this.startHeartbeat(this.socket)
      }
      if (this.calls.size || this.subs.size) {
        this.clearRetry()
        this.use()
      } else {
        this.settle()
      }
      return
    }
    if (this.idle) clearTimeout(this.idle)
    this.idle = null
    if (this.unattended) clearTimeout(this.unattended)
    this.unattended = null
    if (!this.socket) return
    const finishGrace = () => {
      if (this.attended || !this.socket) return
      if (this.calls.size > 0) {
        this.graceExpired = true
        return
      }
      this.closeForGrace()
    }
    if (immediate) return finishGrace()
    this.graceExpired = false
    this.unattended = setTimeout(() => {
      this.unattended = null
      finishGrace()
    }, UNATTENDED_GRACE)
  }

  private closeForGrace() {
    if (this.attended || !this.socket) return
    this.graceExpired = false
    this.clearRetry()
    this.backoff = 0
    this.closingForGrace = true
    this.socket.close(1000)
  }

  /** The computer just resumed from sleep: a half-open socket and its backoff belong to the old sleep. */
  onWake() {
    if (this.refusal) return
    this.clearRetry()
    this.backoff = 0
    this.closingForGrace = false
    this.graceExpired = false
    if (this.socket) {
      const socket = this.socket
      this.socket = null
      this.stopTimers()
      const lost = this.lost()
      this.state = 'idle'
      this.drop(lost)
      socket.close(1000)
    }
    if (this.attended && !this.socket && (this.calls.size || this.subs.size)) this.open()
  }

  private clearRetry() {
    if (this.retry) clearTimeout(this.retry)
    this.retry = null
  }

  /** Ends everything (signed out). */
  close() {
    this.refuse({ status: 0, message: 'Signed out.' }, false)
  }

  // MARK: demand

  private use() {
    if (this.idle) clearTimeout(this.idle)
    this.idle = null
    if (this.attended && !this.socket && !this.retry) this.open()
  }

  /** Nothing left to wait for: the socket goes after `IDLE`, or once an expired unattended grace finishes its calls. */
  private settle() {
    if (!this.socket) return
    if (!this.attended) {
      if (this.graceExpired && !this.calls.size) this.closeForGrace()
      return
    }
    if (this.calls.size || this.subs.size || this.idle) return
    this.idle = setTimeout(() => {
      this.idle = null
      if (this.calls.size || this.subs.size) return
      this.socket?.close(1000)
    }, IDLE)
  }

  // MARK: socket

  private open() {
    let socket: Socket
    try {
      socket = this.setup.dial()
    } catch {
      return this.again()
    }
    this.socket = socket
    this.state = 'connecting'
    this.heard = Date.now()
    socket.addEventListener('message', (e) => {
      if (this.socket !== socket) return
      // A bug here must cost this socket, not the app (an uncaught error in the main process stops it with a dialog).
      try {
        this.receive(String(e.data))
      } catch (error) {
        console.warn('relay channel:', error)
        socket.close(BROKEN)
      }
    })
    socket.addEventListener('close', (e) => this.socket === socket && this.closed(e.code ?? 1006))
    socket.addEventListener('error', () => this.socket === socket && socket.close(BROKEN))
    this.startHeartbeat(socket)
  }

  private startHeartbeat(socket: Socket) {
    if (this.heartbeat) clearInterval(this.heartbeat)
    this.heartbeat = setInterval(() => {
      if (Date.now() - this.heard > SILENCE) socket.close(BROKEN)
      // A socket still opening (a slow network) has nothing to ping yet; silence closes it if it never opens.
      else if (socket.readyState === WebSocket.OPEN) socket.send(PING)
    }, HEARTBEAT)
  }

  private receive(text: string) {
    this.heard = Date.now()
    let wire: Record<string, unknown>
    try {
      wire = JSON.parse(text) as Record<string, unknown>
    } catch {
      return
    }
    switch (wire.t) {
      case 'presence': {
        const presence: RelayPresence = wire.online === true ? 'online' : wire.waking != null ? 'waking' : 'offline'
        // The computer (re)joined: whatever channel there was is gone; a fresh handshake.
        this.drop(presence === 'online' ? unreachable() : asleep(presence))
        if (presence === 'online') {
          if (this.attended || !this.graceExpired || this.calls.size > 0) this.startHandshake()
        } else {
          this.state = presence
        }
        this.setup.onPresence(presence)
        this.settle()
        break
      }
      case 'welcome':
        return this.welcome(wire as { ct: string; sig: string })
      case 'reject':
        return this.rejected(wire)
      case 'f':
        return this.frame(wire as { c: number; d: string })
    }
  }

  private startHandshake() {
    this.hello = deviceHello(this.setup.device, unb64url(this.setup.signKey))
    this.state = 'connecting'
    this.socket?.send(JSON.stringify(this.hello.hello))
    const socket = this.socket
    if (this.handshakeTimer) clearTimeout(this.handshakeTimer)
    this.handshakeTimer = setTimeout(() => this.hello && this.socket === socket && socket?.close(1000), HANDSHAKE)
  }

  private welcome(wire: { ct: string; sig: string }) {
    const hello = this.hello
    if (!hello) return
    this.hello = null
    try {
      this.codec = new FrameCodec(hello.finish(wire))
    } catch {
      // Signed by another key: not the computer this account knows.
      return this.refuse({ status: 401, message: "This computer's identity changed. Remove it from your account and add it again." })
    }
    this.state = 'ready'
    this.backoff = 0
    for (const call of this.calls) if (call.id === null) this.sendCall(call)
    for (const sub of this.subs) if (sub.id === null) this.sendSub(sub)
    this.settle()
  }

  private rejected(wire: Record<string, unknown>) {
    const message = typeof wire.message === 'string' ? wire.message : null
    if (wire.code === 'unauthorized' || wire.code === 'revoked') return this.refuse({ status: 401, message: message ?? "This device isn't allowed on that computer anymore." })
    if (wire.code === 'unsupportedVersion') return this.refuse(versionRefused(versionRefusal(wire)))
    this.socket?.close(1000)
  }

  private frame(wire: { c: number; d: string }) {
    let inner: Inner | undefined
    try {
      inner = this.codec?.open(wire) as Inner | undefined
    } catch {
      this.socket?.close(4002)
      return
    }
    if (!inner || typeof inner.id !== 'number') return
    for (const call of this.calls) {
      if (call.id !== inner.id) continue
      if (!('ok' in inner) && !inner.err) return
      this.calls.delete(call)
      clearTimeout(call.timer)
      if (inner.err) call.reject({ status: inner.err.status ?? 500, message: inner.err.message ?? `Host error ${inner.err.status ?? 500}` })
      else call.resolve(inner.ok)
      return this.settle()
    }
    for (const sub of this.subs) {
      if (sub.id !== inner.id) continue
      if ('ev' in inner) return sub.onEvent(inner.ev)
      if (inner.end || inner.err) {
        this.subs.delete(sub)
        sub.onEnd(inner.err ? { status: inner.err.status ?? 500, message: inner.err.message ?? 'Host error' } : null)
        this.settle()
      }
      return
    }
  }

  private closed(code: number) {
    this.socket = null
    this.stopTimers()
    if (code === 4001 || code === 4003) return this.refuse({ status: 401, message: "This device isn't allowed on that computer anymore." })
    // Closed `4400` without a `reject` first: a host that says nothing of its version, as one before 2.58.1.
    if (code === 4400) return this.refuse(versionRefused({ version: null, minApp: null }))
    this.drop(this.lost())
    this.state = 'idle'
    if (this.closingForGrace) {
      this.closingForGrace = false
      if (this.attended && (this.calls.size || this.subs.size)) this.open()
      return
    }
    if (this.attended && (this.calls.size || this.subs.size)) this.again()
  }

  private stopTimers() {
    if (this.heartbeat) clearInterval(this.heartbeat)
    if (this.handshakeTimer) clearTimeout(this.handshakeTimer)
    if (this.idle) clearTimeout(this.idle)
    if (this.unattended) clearTimeout(this.unattended)
    this.heartbeat = this.handshakeTimer = this.idle = this.unattended = null
    this.hello = null
    this.graceExpired = false
  }

  /** Reconnects after a delay: 1 s doubling to 30 s, full jitter (§7.6). */
  private again() {
    const delay = Math.random() * Math.min(30_000, 1000 * 2 ** this.backoff++)
    this.clearRetry()
    this.retry = setTimeout(() => {
      this.retry = null
      if (this.attended && !this.socket && (this.calls.size || this.subs.size)) this.open()
    }, delay)
  }

  /** Why what waits can't be answered now: the computer away from the relay, or no link at all. */
  private lost(): ChannelError {
    return this.state === 'offline' || this.state === 'waking' ? asleep(this.state) : unreachable()
  }

  /** The channel is gone: what was sent on it can't be answered any more. What still waits to be sent waits on. */
  private drop(error: ChannelError) {
    this.codec = null
    for (const call of this.calls) {
      if (call.id === null) continue
      this.calls.delete(call)
      clearTimeout(call.timer)
      call.reject(error)
    }
    for (const sub of this.subs) {
      if (sub.id === null) continue
      this.subs.delete(sub)
      sub.onEnd(error)
    }
  }

  private refuse(error: ChannelError, report = true) {
    this.refusal = error
    this.state = 'refused'
    this.clearRetry()
    const socket = this.socket
    this.socket = null
    this.stopTimers()
    socket?.close(1000)
    this.codec = null
    for (const call of this.calls) {
      clearTimeout(call.timer)
      call.reject(error)
    }
    for (const sub of this.subs) sub.onEnd(error)
    this.calls.clear()
    this.subs.clear()
    if (report) this.setup.onRefused()
  }

  // MARK: inner RPC

  private sendCall(call: Call) {
    call.id = this.id()
    this.sendInner({ id: call.id, m: call.method, b: call.body ?? null })
  }

  private sendSub(sub: Sub) {
    sub.id = this.id()
    this.sendInner({ id: sub.id, sub: sub.sub, b: sub.body })
  }

  private id() {
    this.nextId = this.nextId >= 0xffff_ffff ? 1 : this.nextId + 1
    return this.nextId
  }

  private sendInner(message: unknown) {
    if (!this.codec || !this.socket) return
    for (const frame of this.codec.seal(message)) this.socket.send(JSON.stringify(frame))
  }
}
