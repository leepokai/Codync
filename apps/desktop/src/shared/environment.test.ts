import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clientOnlyFrom, environmentProfile, hostEnvironmentError, mayManageHostService } from './environment.ts'

test('development installations cannot share production resources or update feed', () => {
  const prod = environmentProfile('main')
  const dev = environmentProfile('dev')
  assert.equal(prod.appId, 'com.pokai.Codync')
  assert.equal(prod.port, 19222)
  assert.equal(prod.dataFolder, '.codync')
  assert.equal(prod.hostLabel, 'com.pokai.codync.host')
  assert.equal(prod.supervisor, 'codync-hostw.exe')
  for (const key of Object.keys(prod) as (keyof typeof prod)[]) assert.notEqual(dev[key], prod[key], key)
  assert.equal(dev.releaseUpdates, false)
})

test('a development app rejects production and old unidentified hosts', () => {
  assert.equal(hostEnvironmentError('main', undefined), null)
  assert.equal(hostEnvironmentError('main', 'main'), null)
  assert.equal(hostEnvironmentError('dev', 'dev'), null)
  assert.ok(hostEnvironmentError('dev', undefined))
  assert.ok(hostEnvironmentError('dev', 'main'))
  assert.ok(hostEnvironmentError('main', 'dev'))
})

test('a client-only app never manages the host service, with or without a dev port', () => {
  // The daemon's name comes from the build, not from CODYNC_HOME: reaching it would stop another copy's host.
  assert.equal(mayManageHostService({ devPort: null, clientOnly: true }), false)
  assert.equal(mayManageHostService({ devPort: 19299, clientOnly: true }), false)
  assert.equal(mayManageHostService({ devPort: 19299, clientOnly: false }), false)
  assert.equal(mayManageHostService({ devPort: null, clientOnly: false }), true)
})

test('the client-only flag is read from 1, true or yes, in any case', () => {
  for (const on of ['1', 'true', 'TRUE', 'yes', 'Yes']) assert.equal(clientOnlyFrom(on), true, on)
  for (const off of [undefined, '', '0', 'false', 'no']) assert.equal(clientOnlyFrom(off), false, String(off))
})
