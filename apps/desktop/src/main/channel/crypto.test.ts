import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { ml_kem768_x25519 as xwing } from '@noble/post-quantum/hybrid.js'
import { b64url, deviceHello, FrameCodec, openFrame, privateKey, rawPublic, sasCommit, sealFrame, unb64url, XWING_CIPHERTEXT, XWING_PUBLIC } from './crypto.ts'

const vectors = JSON.parse(readFileSync(new URL('../../../../../docs/reference/fixtures/remote-relay-vectors.json', import.meta.url), 'utf8'))
const { keys, handshake: hs, frames, sas } = vectors
const device = { key: privateKey(unb64url(keys.deviceSignSeed)), pub: unb64url(keys.deviceSignPub) }
const channelKeys = { d2h: unb64url(hs.kD2H), h2d: unb64url(hs.kH2D) }

test('the hello and the channel keys match the protocol vectors', () => {
  assert.equal(b64url(rawPublic(device.key)), keys.deviceSignPub)
  const d = deviceHello(device, unb64url(keys.hostSignPub), unb64url(hs.deviceEphSeed), unb64url(hs.n))
  assert.deepEqual(Object.keys(d.hello), ['t', 'v', 'dk', 'ek', 'n', 'sig'])
  assert.equal(d.hello.v, 2)
  assert.equal(d.hello.ek, hs.deviceEphPub)
  assert.equal(unb64url(d.hello.ek).length, XWING_PUBLIC)
  assert.equal(b64url(Buffer.concat([Buffer.from('codync/hs1/v2'), unb64url(keys.computerId), device.pub, unb64url(hs.deviceEphPub), unb64url(hs.n)])), hs.hs1SignInput)
  assert.equal(d.hello.sig, hs.hs1Sig)
  const derived = d.finish({ ct: hs.ct, sig: hs.hs2Sig })
  assert.equal(b64url(derived.d2h), hs.kD2H)
  assert.equal(b64url(derived.h2d), hs.kH2D)
})

test("@noble/post-quantum's ml_kem768_x25519 is the vectors' X-Wing", () => {
  const encaps = (pub: string, randomness: string) => xwing.encapsulate(unb64url(pub), unb64url(randomness))
  for (const [seed, pub] of [[keys.hostBoxSeed, keys.hostBoxPub], [hs.deviceEphSeed, hs.deviceEphPub], [vectors.push.pushSeed, vectors.push.pushPub]]) {
    assert.equal(b64url(xwing.keygen(unb64url(seed)).publicKey), pub)
  }
  for (const [pub, v] of [[hs.deviceEphPub, { r: hs.hostEncapsRandomness, ct: hs.ct, ss: hs.sharedSecret }],
    [keys.hostBoxPub, { r: vectors.mailbox.encapsRandomness, ct: vectors.mailbox.kemCt, ss: vectors.mailbox.sharedSecret }],
    [vectors.push.pushPub, { r: vectors.push.encapsRandomness, ct: vectors.push.kemCt, ss: vectors.push.sharedSecret }]] as const) {
    const out = encaps(pub, v.r)
    assert.equal(b64url(out.cipherText), v.ct)
    assert.equal(out.cipherText.length, XWING_CIPHERTEXT)
    assert.equal(b64url(out.sharedSecret), v.ss)
  }
})

test('a welcome another key signed, or one cut short, is refused', () => {
  const d = deviceHello(device, unb64url(keys.deviceSignPub), unb64url(hs.deviceEphSeed), unb64url(hs.n))
  assert.throws(() => d.finish({ ct: hs.ct, sig: hs.hs2Sig }))
  const short = deviceHello(device, unb64url(keys.hostSignPub), unb64url(hs.deviceEphSeed), unb64url(hs.n))
  assert.throws(() => short.finish({ ct: b64url(unb64url(hs.ct).subarray(1)), sig: hs.hs2Sig }))
})

test('each connection has its own X-Wing key', () => {
  assert.notEqual(deviceHello(device, unb64url(keys.hostSignPub)).hello.ek, deviceHello(device, unb64url(keys.hostSignPub)).hello.ek)
})

test('frames match the protocol vectors', () => {
  const codec = new FrameCodec(channelKeys)
  const [first] = codec.seal(JSON.parse(frames[0].message))
  assert.equal(first?.d, frames[0].d)
  assert.deepEqual(codec.open({ c: 0, d: frames[1].d }), JSON.parse(frames[1].message))
  assert.equal(sealFrame(channelKeys.d2h, 1, false, Buffer.from(frames[2].message)), frames[2].d)
  assert.equal(openFrame(channelKeys.d2h, 1, frames[2].d).final, false)
})

test('a frame out of order or tampered with is refused', () => {
  assert.throws(() => new FrameCodec(channelKeys).open({ c: 1, d: frames[1].d }))
  const bad = unb64url(frames[1].d)
  bad[0] = (bad[0] ?? 0) ^ 1
  assert.throws(() => new FrameCodec(channelKeys).open({ c: 0, d: b64url(bad) }))
})

test('a long message goes in 256 KiB chunks and comes back whole', () => {
  const long = { text: 'x'.repeat(600 * 1024) }
  const sealed = new FrameCodec(channelKeys).seal(long)
  assert.equal(sealed.length, 3)
  // The host's side of the same channel opens with the device's sending key.
  const host = new FrameCodec({ d2h: channelKeys.h2d, h2d: channelKeys.d2h })
  const opened = sealed.map((f) => host.open(f))
  assert.deepEqual(opened.slice(0, 2), [undefined, undefined])
  assert.deepEqual(opened[2], long)
})

test('the access request commit matches the protocol vectors', () => {
  assert.equal(b64url(sasCommit(device.pub, unb64url(sas.deviceNonce))), sas.commit)
})
