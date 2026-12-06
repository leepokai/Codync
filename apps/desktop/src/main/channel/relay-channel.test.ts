import assert from 'node:assert/strict'
import { createHash, hkdfSync, sign } from 'node:crypto'
import { mock, test } from 'node:test'
import { ml_kem768_x25519 as xwing } from '@noble/post-quantum/hybrid.js'
import { b64url, computerIdRaw, FrameCodec, privateKey, rawPublic, unb64url } from './crypto.ts'
import type { RelayPresence } from '../../shared/ipc'
import { RelayChannel, type Socket } from './relay-channel.ts'

const hostKey = privateKey(Buffer.alloc(32, 1))
const hostPub = rawPublic(hostKey)
const deviceKey = privateKey(Buffer.alloc(32, 3))
const device = { key: deviceKey, pub: rawPublic(deviceKey) }

type Listener = (event: { data?: unknown; code?: number }) => void

/** The relay and the computer behind it, as one socket. */
class FakeRelay implements Socket {
  readyState: number = WebSocket.OPEN
  sent: Record<string, unknown>[] = []
  closedWith: number | null = null
  codec: FrameCodec | null = null
  /** Off: a computer that turns the hello down; it only keeps it. */
  answersHello = true
  private listeners = new Map<string, Listener[]>()

  addEventListener(type: string, listener: Listener) {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener])
  }
  send(text: string) {
    // As the real WebSocket does.
    if (this.readyState === WebSocket.CONNECTING) throw new Error('InvalidStateError: still connecting')
    const wire = JSON.parse(text) as Record<string, unknown>
    if (wire.t === 'hello' && this.answersHello) return this.welcome(wire as { v: number; dk: string; ek: string; n: string })
    this.sent.push(wire.t === 'f' && this.codec ? (this.codec.open(wire as { c: number; d: string }) as Record<string, unknown>) : wire)
  }
  close(code = 1000) {
    // As the real WebSocket does.
    if (code !== 1000 && (code < 3000 || code > 4999)) throw new Error(`InvalidAccessError: invalid code ${code}`)
    this.closedWith = code
    this.emit('close', { code })
  }
  emit(type: string, event: { data?: unknown; code?: number }) {
    for (const l of this.listeners.get(type) ?? []) l(event)
  }
  push(message: unknown) {
    this.emit('message', { data: JSON.stringify(message) })
  }
  /** An inner message from the computer. */
  answer(inner: unknown) {
    for (const f of this.codec!.seal(inner)) this.push(f)
  }
  welcome(hello: { v: number; dk: string; ek: string; n: string }) {
    assert.equal(hello.v, 2)
    const { cipherText: ct, sharedSecret: ss } = xwing.encapsulate(unb64url(hello.ek))
    const th = createHash('sha256').update(Buffer.concat([Buffer.from('codync/hs2/v2'), computerIdRaw(hostPub), unb64url(hello.dk), unb64url(hello.ek), unb64url(hello.n), ct])).digest()
    const key = (info: string) => Buffer.from(hkdfSync('sha256', ss, th, info, 32))
    // The computer seals with h2d and opens with d2h.
    this.codec = new FrameCodec({ d2h: key('codync/h2d/v2'), h2d: key('codync/d2h/v2') })
    this.push({ t: 'welcome', v: 2, ct: b64url(ct), sig: b64url(sign(null, th, hostKey)) })
  }
}

function channel() {
  const relays: FakeRelay[] = []
  const presences: RelayPresence[] = []
  let refused = 0
  const ch = new RelayChannel({
    computerId: b64url(computerIdRaw(hostPub)),
    signKey: b64url(hostPub),
    device,
    dial: () => {
      const r = new FakeRelay()
      relays.push(r)
      return r
    },
    onRefused: () => void refused++,
    onPresence: (p) => void presences.push(p),
  })
  ch.setAttended(true)
  return { ch, relays, presences, refused: () => refused }
}

const tick = () => new Promise((r) => setImmediate(r))

/** A direct socket: the host's `GET /channel?v=1`, which sends nothing of its own and waits for the hello. */
function directChannel(options: { pairing?: boolean; answersHello?: boolean } = {}) {
  const sockets: FakeRelay[] = []
  const ch = new RelayChannel({
    computerId: b64url(computerIdRaw(hostPub)),
    signKey: b64url(hostPub),
    device,
    route: 'direct',
    pairing: options.pairing,
    dial: () => {
      const socket = new FakeRelay()
      if (options.answersHello === false) socket.answersHello = false
      sockets.push(socket)
      return socket
    },
    onRefused: () => {},
    onPresence: () => {},
  })
  return { ch, sockets }
}

test('a direct channel says hello when its socket opens, without waiting for a relay presence', async () => {
  const { ch, sockets } = directChannel({ answersHello: false })
  // No setAttended: a direct channel is used as soon as it is asked for.
  const answer = ch.call('hello', {}, 5000)
  await tick()
  const socket = sockets[0]!
  socket.emit('open', {})
  await tick()
  const hello = socket.sent[0] as { t?: string; v?: number; dk?: string; ek?: string; n?: string }
  assert.equal(hello.t, 'hello')
  assert.equal(hello.v, 2, 'the v2 (X-Wing) handshake the dev host requires')
  assert.equal(ch.state, 'connecting', 'nothing announced the computer: the hello is out, its welcome is not back')
  socket.welcome(hello as { v: number; dk: string; ek: string; n: string })
  await tick()
  assert.equal(ch.state, 'ready')
  socket.answer({ id: 1, ok: { name: 'Laptop' } })
  assert.deepEqual(await answer, { name: 'Laptop' })
  ch.close()
})

test('a pairing channel asks to be paired in the handshake', async () => {
  const { ch, sockets } = directChannel({ pairing: true })
  const seen: boolean[] = []
  // Closed at the end of the test before the fake could answer `pair`: the rejection is expected, not a failure.
  const pairing = ch.call('pair', {}, 5000)
  pairing.catch(() => undefined)
  await tick()
  const socket = sockets[0]!
  const send = socket.send.bind(socket)
  socket.send = (text: string) => {
    const wire = JSON.parse(text) as { t?: string; pair?: boolean }
    if (wire.t === 'hello') seen.push(wire.pair === true)
    send(text)
  }
  socket.emit('open', {})
  await tick()
  assert.deepEqual(seen, [true])
  ch.close()
  // The fake has no answer for `pair`; the close is the channel ending, not the test failing.
  await new Promise((r) => setImmediate(r))
})

test('a pairing channel sends no keepalive across the approval wait', async () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, sockets } = directChannel({ pairing: true, answersHello: false })
    const pairing = ch.call('pair', {}, 150_000)
    pairing.catch(() => undefined)
    await tick()
    const socket = sockets[0]!
    socket.emit('open', {})
    await tick()
    const hello = socket.sent[0] as { v: number; dk: string; ek: string; n: string }
    socket.welcome(hello)
    await new Promise((r) => setImmediate(r))
    const before = socket.sent.length
    // Three heartbeat intervals. A channel that probed would have sent `hello` into a host that drains it without
    // answering (pairing.rs), timed out, and closed the socket the user is still deciding on.
    for (let i = 0; i < 3; i++) {
      mock.timers.tick(15_000)
      await new Promise((r) => setImmediate(r))
    }
    assert.deepEqual(socket.sent.slice(before), [], 'nothing is probed while the host waits for its user')
    assert.equal(socket.closedWith, null, 'the socket is not closed by a probe timing out')
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a socket that never opens is closed, so a pairing moves on instead of waiting out its approval timeout', () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const sockets: FakeRelay[] = []
    const ch = new RelayChannel({
      computerId: b64url(computerIdRaw(hostPub)),
      signKey: b64url(hostPub),
      device,
      route: 'direct',
      pairing: true,
      dial: () => {
        // A blackholed address: the socket stays CONNECTING, as one behind a dropped route does.
        const socket = new FakeRelay()
        socket.readyState = WebSocket.CONNECTING
        sockets.push(socket)
        return socket
      },
      onRefused: () => {},
      onPresence: () => {},
    })
    const pairing = ch.call('pair', { code: 'c', name: 'e2e', platform: 'android' }, 150_000)
    pairing.catch(() => undefined)
    mock.timers.tick(8_000)
    assert.equal(sockets[0]!.closedWith, 4000, 'the socket is given up on, not left to the call timeout')
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a pairing whose socket drops rejects instead of retrying a spent code', async () => {
  const { ch, sockets } = directChannel({ pairing: true, answersHello: false })
  const pairing = ch.call('pair', { code: 'c', name: 'e2e', platform: 'android' }, 150_000)
  await tick()
  sockets[0]!.emit('open', {})
  await tick()
  // The host never answers: the socket goes, as one that failed to open or was cut does.
  sockets[0]!.emit('close', { code: 1006 })
  await assert.rejects(pairing, { status: 0, message: /Can't reach your computer/ })
  assert.equal(sockets.length, 1, 'no second dial: the caller walks the addresses, not this channel')
  ch.close()
})

// Which address a reconnect picks is `shared/address-cycle.test.ts`; this covers that a reconnect dials again at all.
test('a direct channel dials again after its socket drops', async () => {
  const dialed: string[] = []
  const ch = new RelayChannel({
    computerId: b64url(computerIdRaw(hostPub)),
    signKey: b64url(hostPub),
    device,
    route: 'direct',
    dial: () => {
      dialed.push(`ws://host-${dialed.length + 1}/channel?v=1`)
      const socket = new FakeRelay()
      sockets.push(socket)
      return socket
    },
    onRefused: () => {},
    onPresence: () => {},
  })
  const sockets: FakeRelay[] = []
  const first = ch.call('hello', {}, 5000)
  await tick()
  sockets[0]!.emit('open', {})
  await tick()
  sockets[0]!.answer({ id: 1, ok: {} })
  await first
  // The socket drops (as the browser reports it): the channel reconnects, and the dial runs again.
  sockets[0]!.emit('close', { code: 1006 })
  const retry = ch.call('hello', {}, 5000)
  await new Promise((r) => setTimeout(r, 1200))
  assert.equal(dialed.length, 2, 'a reconnect dials again rather than reusing the dropped socket')
  sockets[1]!.emit('open', {})
  await tick()
  sockets[1]!.answer({ id: 2, ok: {} })
  assert.deepEqual(await retry, {})
  ch.close()
})

test('a direct channel sends no JSON ping, which the host would take as a bad frame', async () => {
  const { ch, sockets } = directChannel()
  const answer = ch.call('hello', {}, 5000)
  await tick()
  const socket = sockets[0]!
  socket.emit('open', {})
  await tick()
  socket.answer({ id: 1, ok: {} })
  await answer
  const before = socket.sent.length
  // The heartbeat fires at 30 s; advancing time would need fake timers, so assert nothing ping-shaped was sent.
  assert.equal(socket.sent.slice(before).some((m) => (m as { t?: string }).t === 'ping'), false)
  ch.close()
})

test('a call waits while the computer sleeps, then goes out once it is back', async () => {
  const { ch, relays } = channel()
  const answer = ch.call('hello', {}, 5000)
  const relay = relays[0]!
  relay.push({ t: 'presence', online: false, lastSeenAt: 1 })
  assert.equal(ch.state, 'offline')
  relay.push({ t: 'presence', online: true })
  await tick()
  assert.equal(ch.state, 'ready')
  assert.deepEqual(relay.sent.at(-1), { id: 1, m: 'hello', b: {} })
  relay.answer({ id: 1, ok: { name: 'Codync Cloud' } })
  assert.deepEqual(await answer, { name: 'Codync Cloud' })
  ch.close()
})

test('a subscription gets its events and ends when the socket drops; a sleeping computer times out as offline', async () => {
  const { ch, relays } = channel()
  const events: unknown[] = []
  let ended: unknown = 'open'
  ch.subscribe('events', { since: 4, client: 'desktop' }, (e) => events.push(e), (e) => (ended = e))
  const relay = relays[0]!
  relay.push({ t: 'presence', online: true })
  await tick()
  assert.deepEqual(relay.sent.at(-1), { id: 1, sub: 'events', b: { since: 4, client: 'desktop' } })
  relay.answer({ id: 1, ev: { type: 'hello', rev: 4 } })
  assert.deepEqual(events, [{ type: 'hello', rev: 4 }])
  relay.push({ t: 'presence', online: false, lastSeenAt: 2 })
  assert.deepEqual(ended, { status: 0, message: 'Your computer is offline.', presence: 'offline' })
  await assert.rejects(ch.call('hello', {}, 20), { presence: 'offline' })
  ch.close()
})

test('a computer the relay is waking is told at once, and a call waits through the wake', async () => {
  const { ch, relays, presences } = channel()
  const answer = ch.call('hello', {}, 5000)
  const relay = relays[0]!
  relay.push({ t: 'presence', online: false, lastSeenAt: 2, waking: 3 })
  assert.deepEqual(presences, ['waking'])
  // One that gives up first says the computer is still on its way.
  await assert.rejects(ch.call('hello', {}, 20), { presence: 'waking', message: 'Still waking the computer: try again in a moment.' })
  relay.push({ t: 'presence', online: false, lastSeenAt: 2, waking: null })
  relay.push({ t: 'presence', online: true })
  await tick()
  relay.answer({ id: 1, ok: { name: 'Codync Cloud' } })
  assert.deepEqual(await answer, { name: 'Codync Cloud' })
  assert.deepEqual(presences, ['waking', 'offline', 'online'])
  ch.close()
})

test('a computer that turns this device away stops the channel for good', async () => {
  const { ch, relays, refused } = channel()
  const answer = ch.call('hello', {}, 5000)
  relays[0]!.push({ t: 'presence', online: true })
  relays[0]!.push({ t: 'reject', code: 'revoked' })
  await assert.rejects(answer, { status: 401 })
  assert.equal(refused(), 1)
  await assert.rejects(ch.call('hello', {}, 5000), { status: 401 })
  assert.equal(relays.length, 1)
})

test('a computer that wants a newer app says so: the refusal carries its version and minApp', async () => {
  const { ch, relays, refused } = channel()
  const answer = ch.call('hello', {}, 5000)
  relays[0]!.answersHello = false
  relays[0]!.push({ t: 'presence', online: true })
  // Hosts from 2.58.1 answer a hello they can't take (an older app's) with plaintext, then close 4400.
  relays[0]!.push({ t: 'reject', code: 'unsupportedVersion', message: 'Update Codync', version: '2.60.0', minApp: '2.60.0' })
  relays[0]!.close(4400)
  await assert.rejects(answer, { status: 426, versionRefusal: { version: '2.60.0', minApp: '2.60.0' } })
  assert.equal(refused(), 1)
  assert.equal(relays.length, 1)
})

test('a computer too old for the X-Wing handshake refuses it without saying its version', async () => {
  const { ch, relays } = channel()
  const answer = ch.call('hello', {}, 5000)
  relays[0]!.answersHello = false
  relays[0]!.push({ t: 'presence', online: true })
  relays[0]!.push({ t: 'reject', code: 'unsupportedVersion', message: 'Unsupported protocol version' })
  await assert.rejects(answer, { status: 426, versionRefusal: { version: null, minApp: null } })
  // No fallback to an older handshake: what went out is one v2 hello.
  assert.deepEqual(relays[0]!.sent.map((m) => [m.t, m.v]), [['hello', 2]])
  assert.equal(relays.length, 1)
  await assert.rejects(ch.call('hello', {}, 5000), { status: 426 })
})

test('a close 4400 with no reject reads as a host too old to say its version', async () => {
  const { ch, relays, refused } = channel()
  const answer = ch.call('hello', {}, 5000)
  relays[0]!.answersHello = false
  relays[0]!.push({ t: 'presence', online: true })
  relays[0]!.close(4400)
  await assert.rejects(answer, { status: 426, versionRefusal: { version: null, minApp: null } })
  assert.equal(refused(), 1)
})

test('nobody looking at the window closes the socket; calls wait until someone looks again', async () => {
  const { ch, relays } = channel()
  const first = ch.call('hello', {}, 5000)
  relays[0]!.push({ t: 'presence', online: true })
  await tick()
  relays[0]!.answer({ id: 1, ok: {} })
  await first
  ch.setAttended(false)
  assert.equal(relays[0]!.closedWith, 1000)
  const waiting = ch.call('routines', {}, 5000)
  await tick()
  assert.equal(relays.length, 1)
  ch.setAttended(true)
  assert.equal(relays.length, 2)
  relays[1]!.push({ t: 'presence', online: true })
  await tick()
  relays[1]!.answer({ id: 2, ok: { routines: [] } })
  assert.deepEqual(await waiting, { routines: [] })
  ch.close()
})

test('an open socket is pinged; one still opening is not, and is closed if it never opens', () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays } = channel()
    // eslint-disable-next-line no-restricted-syntax -- the test watches the pings: the call is left pending
    void ch.call('hello', {}, 600_000).catch(() => {})
    const pinged = () => relays[0]!.sent.some((m) => m.t === 'ping')
    mock.timers.tick(30_000)
    assert.ok(pinged())
    relays[0]!.sent = []
    relays[0]!.readyState = WebSocket.CONNECTING
    mock.timers.tick(31_000)
    assert.ok(!pinged())
    assert.equal(relays[0]!.closedWith, null)
    mock.timers.tick(30_000)
    assert.equal(relays[0]!.closedWith, 4000)
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a socket that goes quiet or fails is closed and dialed again', async () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays } = channel()
    const answer = ch.call('hello', {}, 600_000)
    relays[0]!.emit('error', {})
    assert.equal(relays[0]!.closedWith, 4000)
    mock.timers.tick(31_000)
    assert.equal(relays.length, 2)
    relays[1]!.push({ t: 'presence', online: true })
    mock.timers.tick(120_000)
    assert.equal(relays[1]!.closedWith, 4000)
    ch.close()
    await assert.rejects(answer)
  } finally {
    mock.timers.reset()
  }
})
