import assert from 'node:assert/strict'
import { createHash, hkdfSync, sign } from 'node:crypto'
import { mock, test } from 'node:test'
import { ml_kem768_x25519 as xwing } from '@noble/post-quantum/hybrid.js'
import { b64url, computerIdRaw, FrameCodec, privateKey, rawPublic, unb64url } from './crypto.ts'
import type { RelayPresence } from '../../shared/ipc'
import type { RelaySocketDrop } from '../../shared/analytics'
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
  private welcome(hello: { v: number; dk: string; ek: string; n: string }) {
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
  const dropped: RelaySocketDrop[] = []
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
    onDropped: (cause) => void dropped.push(cause),
  })
  ch.setAttended(true)
  return { ch, relays, presences, dropped, refused: () => refused }
}

const tick = () => new Promise((r) => setImmediate(r))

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
    mock.timers.tick(15_000)
    assert.ok(pinged())
    relays[0]!.sent = []
    relays[0]!.readyState = WebSocket.CONNECTING
    mock.timers.tick(16_000)
    assert.ok(!pinged())
    assert.equal(relays[0]!.closedWith, null)
    mock.timers.tick(15_000)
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

test('a socket silent past 35 s is given up on at the next heartbeat, and reported as silent', () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays, dropped } = channel()
    // eslint-disable-next-line no-restricted-syntax -- the test watches the socket: the call is left pending
    void ch.call('hello', {}, 600_000).catch(() => {})
    relays[0]!.push({ t: 'presence', online: true })
    mock.timers.tick(30_000)
    assert.equal(relays[0]!.closedWith, null)
    mock.timers.tick(15_000)
    assert.equal(relays[0]!.closedWith, 4000)
    assert.deepEqual(dropped, ['silent'])
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('waking from sleep drops the socket at once and dials again without waiting out a backoff', async () => {
  const { ch, relays, dropped } = channel()
  let ended: unknown = 'open'
  ch.subscribe('events', { since: 4, client: 'desktop' }, () => {}, (e) => (ended = e))
  relays[0]!.push({ t: 'presence', online: true })
  await tick()
  assert.equal(ch.state, 'ready')
  ch.wake()
  // The old socket may be half-open: it goes now, and what was sent on it ends so the window subscribes again.
  assert.equal(relays[0]!.closedWith, 4000)
  assert.deepEqual(ended, { status: 0, message: "Can't reach your computer. Is it on and connected to the internet?" })
  assert.deepEqual(dropped, ['wake'])
  const answer = ch.call('hello', {}, 5000)
  assert.equal(relays.length, 2)
  relays[1]!.push({ t: 'presence', online: true })
  await tick()
  relays[1]!.answer({ id: 2, ok: { name: 'Codync Cloud' } })
  assert.deepEqual(await answer, { name: 'Codync Cloud' })
  ch.close()
})

test('a wake while a reconnect waits out its backoff dials at once', () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays, dropped } = channel()
    // eslint-disable-next-line no-restricted-syntax -- the test watches the dials: the call is left pending
    void ch.call('hello', {}, 600_000).catch(() => {})
    relays[0]!.emit('error', {})
    assert.equal(relays.length, 1)
    ch.wake()
    assert.equal(relays.length, 2)
    // No socket was dropped by the wake itself.
    assert.deepEqual(dropped, [])
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a wake with nothing waiting, or with nobody looking, opens nothing', () => {
  const { ch, relays, dropped } = channel()
  ch.wake()
  assert.equal(relays.length, 0)
  // eslint-disable-next-line no-restricted-syntax -- the call is left pending while nobody looks
  void ch.call('hello', {}, 600_000).catch(() => {})
  ch.setAttended(false)
  ch.wake()
  assert.equal(relays.length, 1)
  assert.deepEqual(dropped, [])
  ch.close()
})

test('a wake in the middle of a handshake starts over on a new socket, and the old one changes nothing after', async () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays, dropped, refused } = channel()
    const answer = ch.call('hello', {}, 600_000)
    relays[0]!.answersHello = false
    relays[0]!.push({ t: 'presence', online: true })
    assert.equal(ch.state, 'connecting')
    ch.wake()
    assert.deepEqual(dropped, ['wake'])
    assert.equal(relays.length, 2)
    // What the abandoned socket still says, its late close as a refusal included, reaches nobody.
    relays[0]!.push({ t: 'presence', online: false })
    relays[0]!.emit('close', { code: 4001 })
    assert.equal(refused(), 0)
    assert.equal(ch.state, 'connecting')
    // Nor do the old socket's handshake limit, heartbeat or a leftover backoff touch the new one.
    mock.timers.tick(14_000)
    assert.equal(relays.length, 2)
    assert.equal(relays[1]!.closedWith, null)
    relays[1]!.push({ t: 'presence', online: true })
    assert.equal(ch.state, 'ready')
    relays[1]!.answer({ id: 1, ok: { name: 'Codync Cloud' } })
    assert.deepEqual(await answer, { name: 'Codync Cloud' })
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a wake while the computer is asleep keeps the waiting call and dials once', async () => {
  const { ch, relays, dropped } = channel()
  const answer = ch.call('hello', {}, 5000)
  relays[0]!.push({ t: 'presence', online: false, waking: 1 })
  assert.equal(ch.state, 'waking')
  ch.wake()
  assert.deepEqual(dropped, ['wake'])
  assert.equal(relays.length, 2)
  relays[1]!.push({ t: 'presence', online: true })
  await tick()
  relays[1]!.answer({ id: 1, ok: {} })
  assert.deepEqual(await answer, {})
  ch.close()
})

test('a silent socket is dialed again once, after the backoff', () => {
  mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] })
  try {
    const { ch, relays, dropped } = channel()
    // eslint-disable-next-line no-restricted-syntax -- the test watches the dials: the call is left pending
    void ch.call('hello', {}, 600_000).catch(() => {})
    mock.timers.tick(45_000)
    assert.deepEqual(dropped, ['silent'])
    relays[0]!.emit('close', { code: 1006 })
    mock.timers.tick(1000)
    assert.equal(relays.length, 2)
    mock.timers.tick(10_000)
    assert.equal(relays.length, 2)
    assert.deepEqual(dropped, ['silent'])
    ch.close()
  } finally {
    mock.timers.reset()
  }
})

test('a confirmed browser share cannot wait for a sleeping computer to reconnect', async () => {
  const { ch, relays } = channel()
  const hello = ch.call('hello', {}, 5000)
  const relay = relays[0]!
  relay.push({ t: 'presence', online: false, lastSeenAt: 1 })
  const share = ch.call('browserShare', { botId: 'demo', address: 'https://example.org/' }, 1000)
  const refused = assert.rejects(share)
  relay.push({ t: 'presence', online: true })
  await tick()
  relay.answer({ id: 1, ok: {} })
  await hello
  await refused
  ch.close()
  assert.equal(relay.sent.some((request) => request.m === 'browserShare'), false)
})
