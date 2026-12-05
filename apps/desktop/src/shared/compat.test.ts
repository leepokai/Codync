import assert from 'node:assert/strict'
import { test } from 'node:test'
import { appHeader, checkVersions, isBelow, MIN_HOST, parseVersion, refusalMismatch } from './compat.ts'

test('versions parse like the host and the iPhone app', () => {
  assert.deepEqual(parseVersion('v2.6'), [2, 6, 0])
  assert.deepEqual(parseVersion('2.6.3-beta+1'), [2, 6, 3])
  assert.equal(parseVersion('2.x'), null)
  assert.equal(isBelow('2.6.3', '2.7.0'), true)
  assert.equal(isBelow('2.10.0', '2.9.9'), false)
  assert.equal(isBelow('garbage', '9.9.9'), false)
})

test('the side that must update', () => {
  assert.deepEqual(checkVersions('2.6.0', '2.7.0', '2.7.0'), { kind: 'updateApp', minimum: '2.7.0' })
  assert.deepEqual(checkVersions('2.58.1', '2.58.0', null), { kind: 'updateHost', version: '2.58.0', minimum: MIN_HOST })
  assert.equal(checkVersions('2.58.1', MIN_HOST, '2.3.0'), null)
})

test('the cloud learns this app version and the host it needs', () => {
  assert.equal(appHeader('2.25.0'), `desktop/2.25.0; minHost=${MIN_HOST}`)
})

test('a turned-down handshake names the side to update', () => {
  // A host from 2.58.1 says its version and the oldest app it takes.
  assert.deepEqual(refusalMismatch('2.58.1', { version: '2.70.0', minApp: '2.60.0' }, null), { kind: 'updateApp', minimum: '2.60.0' })
  // A minApp this app already meets: the host's own version is the one to reach.
  assert.deepEqual(refusalMismatch('2.60.0', { version: '2.70.0', minApp: '2.60.0' }, null), { kind: 'updateApp', minimum: '2.70.0' })
  // One before it says neither: it has no X-Wing and must update; its version only if this app heard it before.
  assert.deepEqual(refusalMismatch('2.58.1', { version: null, minApp: null }, null), { kind: 'updateHost', version: null, minimum: MIN_HOST })
  assert.deepEqual(refusalMismatch('2.58.1', { version: null, minApp: null }, '2.57.0'), { kind: 'updateHost', version: '2.57.0', minimum: MIN_HOST })
})
