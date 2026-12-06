import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { test } from 'node:test'
import { channelUrl, directUrls, isPairLink, PairLinkError, parsePairLink } from './pair-link.ts'

const codes = Buffer.alloc(16, 8).toString('base64url')
const signKey = Buffer.alloc(32, 1).toString('base64url')
/** `Computer.id`: the signing key's first 16 SHA-256 bytes, as the host and phones compute it. */
const computerId = () => createHash('sha256').update(Buffer.from(signKey, 'base64url')).digest().subarray(0, 16).toString('base64url')

const link = (fields: Record<string, string>, scheme = 'codync') =>
  `${scheme}://pair?` +
  Object.entries({
    v: '4',
    name: 'Acceptance computer',
    id: computerId(),
    sk: signKey,
    code: codes,
    urls: 'http://192.168.1.2:19222,https://example.test:19222',
    cloud: 'https://api.codync.dev',
    ...fields,
  })
    .map(([k, v]) => `${k}=${encodeURIComponent(v)}`)
    .join('&')

test('a pairing link gives the saved computer and the one-time code, never the code in the computer', () => {
  const parsed = parsePairLink(link({}))
  assert.ok(parsed)
  assert.equal(parsed.code, codes)
  assert.deepEqual(parsed.computer, {
    id: computerId(),
    name: 'Acceptance computer',
    signKey,
    urls: ['http://192.168.1.2:19222', 'https://example.test:19222'],
    cloud: 'https://api.codync.dev',
  })
  assert.equal('code' in parsed.computer, false)
})

test("text that isn't a pairing link is ignored, so connector callbacks keep working", () => {
  for (const value of ['codync://oauth?code=x', 'https://example.test', 'codync://pair', 'not a url', '']) {
    assert.equal(parsePairLink(value), undefined, value)
  }
  assert.equal(isPairLink('codync://oauth?code=x'), false)
  assert.equal(isPairLink(link({})), true)
})

test('a v3 link (box key, older handshake) asks for an update instead of failing obscurely', () => {
  assert.throws(() => parsePairLink(link({ v: '3' })), (error: unknown) => error instanceof PairLinkError && error.kind === 'outdatedHost')
  assert.throws(() => parsePairLink(link({ v: '2' })), (error: unknown) => error instanceof PairLinkError && error.kind === 'outdatedHost')
})

test('a link carries no box key any more, and the host id is the signing key', () => {
  const parsed = parsePairLink(link({}))
  assert.ok(parsed)
  assert.equal('bk' in parsed.computer, false)
  assert.equal(createHash('sha256').update(Buffer.from(parsed.computer.signKey, 'base64url')).digest().subarray(0, 16).toString('base64url'), parsed.computer.id)
})

test('a damaged or repeated field is refused, and a link with no reachable address too', () => {
  assert.throws(() => parsePairLink(link({ sk: Buffer.alloc(8).toString('base64url') })), (error: unknown) => error instanceof PairLinkError && error.kind === 'invalid')
  assert.throws(() => parsePairLink(`${link({})}&code=${codes}`), (error: unknown) => error instanceof PairLinkError && error.kind === 'invalid')
  assert.throws(
    () => parsePairLink(link({ urls: 'not-a-url', cloud: '' })),
    (error: unknown) => error instanceof PairLinkError && error.kind === 'noAddress',
  )
})

test('addresses are deduplicated to their roots, unusable ones dropped, and the order the computer sent kept', () => {
  assert.deepEqual(
    directUrls('http://10.0.0.2:19222, http://10.0.0.2:19222/,not-a-url,ftp://x:1,https://host.example:8443/path'),
    ['http://10.0.0.2:19222', 'https://host.example:8443'],
  )
})

test('an address becomes the host direct channel socket', () => {
  assert.equal(channelUrl('http://192.168.1.2:19222'), 'ws://192.168.1.2:19222/channel?v=1')
  assert.equal(channelUrl('https://host.example:8443'), 'wss://host.example:8443/channel?v=1')
  assert.equal(channelUrl('not a url'), null)
})

test('the dev scheme and the bundle-id scheme pair the same way', () => {
  assert.ok(parsePairLink(link({}, 'codync-dev')))
  assert.ok(parsePairLink(link({}, 'com.pokai.Codync')))
})
